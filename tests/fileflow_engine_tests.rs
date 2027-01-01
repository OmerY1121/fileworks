use fileonaut::modules::fileflow::{
    Action, Condition, MAX_ACTIONS, MAX_CONDITIONS, Trigger, Workflow, WorkflowError,
    engine::{ExecutionGraph, Next, Node, RunState, StepHandler},
};
use std::collections::VecDeque;

fn workflow() -> Workflow {
    Workflow {
        name: "Process report".into(),
        trigger: Trigger::Manual {},
        conditions: vec![
            Condition::Extension {
                value: "csv".into(),
            },
            Condition::NameContains {
                value: "report".into(),
            },
        ],
        actions: vec![
            Action::Copy {
                destination: "copy.csv".into(),
            },
            Action::Move {
                destination: "moved.csv".into(),
            },
        ],
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Call {
    Evaluate(Condition),
    Act(Action),
}

#[derive(Default)]
struct Recorder {
    decisions: VecDeque<Result<bool, &'static str>>,
    action_error: Option<&'static str>,
    calls: Vec<Call>,
}

impl StepHandler for Recorder {
    type Error = &'static str;

    fn evaluate(&mut self, condition: &Condition) -> Result<bool, Self::Error> {
        self.calls.push(Call::Evaluate(condition.clone()));
        self.decisions.pop_front().expect("unexpected condition")
    }

    fn act(&mut self, action: &Action) -> Result<(), Self::Error> {
        self.calls.push(Call::Act(action.clone()));
        self.action_error.map_or(Ok(()), Err)
    }
}

#[test]
fn v1_runs_filters_then_actions_in_document_order_once() {
    let workflow = workflow();
    let graph = ExecutionGraph::from_workflow(&workflow).unwrap();
    let mut run = graph.start();
    let mut handler = Recorder {
        decisions: [Ok(true), Ok(true)].into(),
        ..Recorder::default()
    };
    for state in [
        RunState::Ready(1),
        RunState::Ready(2),
        RunState::Ready(3),
        RunState::Completed,
    ] {
        assert_eq!(run.step(&mut handler), Ok(state));
    }
    assert_eq!(run.step(&mut handler), Ok(RunState::Completed));
    run.cancel();
    assert_eq!(run.state(), RunState::Completed);
    assert_eq!(
        handler.calls,
        [
            Call::Evaluate(workflow.conditions[0].clone()),
            Call::Evaluate(workflow.conditions[1].clone()),
            Call::Act(workflow.actions[0].clone()),
            Call::Act(workflow.actions[1].clone()),
        ]
    );
}

#[test]
fn v1_filter_miss_short_circuits_remaining_steps() {
    let workflow = workflow();
    let graph = ExecutionGraph::from_workflow(&workflow).unwrap();
    let mut run = graph.start();
    let mut handler = Recorder {
        decisions: [Ok(false)].into(),
        ..Recorder::default()
    };
    assert_eq!(run.step(&mut handler), Ok(RunState::Skipped));
    assert_eq!(run.step(&mut handler), Ok(RunState::Skipped));
    assert_eq!(
        handler.calls,
        [Call::Evaluate(workflow.conditions[0].clone())]
    );
}

#[test]
fn explicit_match_and_miss_branches_select_different_actions() {
    let workflow = workflow();
    let graph = ExecutionGraph::new(
        &workflow,
        vec![
            Node::Condition {
                index: 0,
                on_match: Next::Node(1),
                on_miss: Next::Node(2),
            },
            Node::Action {
                index: 0,
                next: Next::Complete,
            },
            Node::Action {
                index: 1,
                next: Next::Complete,
            },
        ],
    )
    .unwrap();
    for (matches, node, action) in [(true, 1, 0), (false, 2, 1)] {
        let mut run = graph.start();
        let mut handler = Recorder {
            decisions: [Ok(matches)].into(),
            ..Recorder::default()
        };
        assert_eq!(run.step(&mut handler), Ok(RunState::Ready(node)));
        assert_eq!(run.step(&mut handler), Ok(RunState::Completed));
        assert_eq!(
            handler.calls,
            [
                Call::Evaluate(workflow.conditions[0].clone()),
                Call::Act(workflow.actions[action].clone()),
            ]
        );
    }
}

#[test]
fn rejects_empty_invalid_cyclic_unreachable_and_oversized_graphs() {
    let workflow = workflow();
    let action = Node::Action {
        index: 0,
        next: Next::Complete,
    };
    for nodes in [
        vec![],
        vec![Node::Action {
            index: 0,
            next: Next::Node(0),
        }],
        vec![Node::Action {
            index: 0,
            next: Next::Node(1),
        }],
        vec![Node::Action {
            index: 2,
            next: Next::Complete,
        }],
        vec![Node::Condition {
            index: 2,
            on_match: Next::Complete,
            on_miss: Next::Skip,
        }],
        vec![action, action],
    ] {
        assert!(matches!(
            ExecutionGraph::new(&workflow, nodes),
            Err(WorkflowError::Invalid(_))
        ));
    }
    assert!(matches!(
        ExecutionGraph::new(&workflow, vec![action; MAX_ACTIONS + MAX_CONDITIONS + 1]),
        Err(WorkflowError::LimitExceeded(_))
    ));
}

#[test]
fn pause_resumes_at_same_step_and_cancel_prevents_further_dispatch() {
    let mut workflow = workflow();
    workflow.conditions.clear();
    let graph = ExecutionGraph::from_workflow(&workflow).unwrap();
    let mut run = graph.start();
    let mut handler = Recorder::default();

    run.pause();
    assert_eq!(run.step(&mut handler), Ok(RunState::Paused(0)));
    assert!(handler.calls.is_empty());
    run.resume();
    assert_eq!(run.step(&mut handler), Ok(RunState::Ready(1)));
    run.pause();
    assert_eq!(run.step(&mut handler), Ok(RunState::Paused(1)));
    run.cancel();
    run.resume();
    assert_eq!(run.step(&mut handler), Ok(RunState::Cancelled));
    assert_eq!(handler.calls, [Call::Act(workflow.actions[0].clone())]);

    let mut run = graph.start();
    run.cancel();
    assert_eq!(run.step(&mut handler), Ok(RunState::Cancelled));
    assert_eq!(handler.calls.len(), 1);
}

#[test]
fn handler_errors_stop_without_retry_or_downstream_actions() {
    let mut workflow = workflow();
    let graph = ExecutionGraph::from_workflow(&workflow).unwrap();
    let mut run = graph.start();
    let mut handler = Recorder {
        decisions: [Err("filter failed")].into(),
        ..Recorder::default()
    };
    assert_eq!(run.step(&mut handler), Err("filter failed"));
    assert_eq!(run.step(&mut handler), Ok(RunState::Failed));
    assert_eq!(handler.calls.len(), 1);

    workflow.conditions.clear();
    let graph = ExecutionGraph::from_workflow(&workflow).unwrap();
    let mut run = graph.start();
    let mut handler = Recorder {
        action_error: Some("action failed"),
        ..Recorder::default()
    };
    assert_eq!(run.step(&mut handler), Err("action failed"));
    assert_eq!(run.step(&mut handler), Ok(RunState::Failed));
    assert_eq!(handler.calls, [Call::Act(workflow.actions[0].clone())]);
}

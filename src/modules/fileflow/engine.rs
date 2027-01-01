//! A bounded, step-driven FileFlow execution graph.
use super::{Action, Condition, MAX_ACTIONS, MAX_CONDITIONS, Workflow, WorkflowError};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Next {
    Node(usize),
    Complete,
    Skip,
}

/// Indices select an item from the workflow's conditions or actions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Node {
    Condition {
        index: usize,
        on_match: Next,
        on_miss: Next,
    },
    Action {
        index: usize,
        next: Next,
    },
}

#[derive(Debug)]
pub struct ExecutionGraph<'a> {
    workflow: &'a Workflow,
    nodes: Vec<Node>,
}

impl<'a> ExecutionGraph<'a> {
    /// Compile the v1 document's all-of filters and ordered actions.
    pub fn from_workflow(workflow: &'a Workflow) -> Result<Self, WorkflowError> {
        workflow.validate()?;
        let conditions = workflow.conditions.len();
        let actions = workflow.actions.len();
        let mut nodes = Vec::with_capacity(conditions + actions);
        for index in 0..conditions {
            nodes.push(Node::Condition {
                index,
                on_match: Next::Node(index + 1),
                on_miss: Next::Skip,
            });
        }
        for index in 0..actions {
            nodes.push(Node::Action {
                index,
                next: if index + 1 == actions {
                    Next::Complete
                } else {
                    Next::Node(conditions + index + 1)
                },
            });
        }
        Ok(Self { workflow, nodes })
    }

    /// Build a graph with explicit branches. Node zero is the entry and edges
    /// must point forward, so the graph cannot loop or revisit a node.
    pub fn new(workflow: &'a Workflow, nodes: Vec<Node>) -> Result<Self, WorkflowError> {
        workflow.validate()?;
        if nodes.is_empty() {
            return Err(WorkflowError::Invalid("Workflow graph has no entry node"));
        }
        if nodes.len() > MAX_ACTIONS + MAX_CONDITIONS {
            return Err(WorkflowError::LimitExceeded(
                "Too many workflow graph nodes",
            ));
        }

        let mut reachable = vec![false; nodes.len()];
        reachable[0] = true;
        for (position, node) in nodes.iter().enumerate() {
            if !reachable[position] {
                return Err(WorkflowError::Invalid("Unreachable workflow graph node"));
            }
            let targets = match *node {
                Node::Condition {
                    index,
                    on_match,
                    on_miss,
                } if index < workflow.conditions.len() => [Some(on_match), Some(on_miss)],
                Node::Action { index, next } if index < workflow.actions.len() => {
                    [Some(next), None]
                }
                _ => {
                    return Err(WorkflowError::Invalid(
                        "Workflow graph references a missing block",
                    ));
                }
            };
            for target in targets.into_iter().flatten() {
                if let Next::Node(index) = target {
                    if index <= position || index >= nodes.len() {
                        return Err(WorkflowError::Invalid(
                            "Workflow graph requires a forward edge",
                        ));
                    }
                    reachable[index] = true;
                }
            }
        }
        Ok(Self { workflow, nodes })
    }

    pub fn start(&self) -> Run<'_, 'a> {
        Run {
            graph: self,
            state: RunState::Ready(0),
        }
    }
}

/// The host supplies condition evaluation and action handling. A host that
/// executes file operations must enforce approval and journal requirements.
pub trait StepHandler {
    type Error;

    fn evaluate(&mut self, condition: &Condition) -> Result<bool, Self::Error>;
    fn act(&mut self, action: &Action) -> Result<(), Self::Error>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunState {
    Ready(usize),
    Paused(usize),
    Completed,
    Skipped,
    Cancelled,
    Failed,
}

#[derive(Debug)]
pub struct Run<'graph, 'workflow> {
    graph: &'graph ExecutionGraph<'workflow>,
    state: RunState,
}

impl Run<'_, '_> {
    pub fn state(&self) -> RunState {
        self.state
    }

    pub fn pause(&mut self) {
        if let RunState::Ready(index) = self.state {
            self.state = RunState::Paused(index);
        }
    }

    pub fn resume(&mut self) {
        if let RunState::Paused(index) = self.state {
            self.state = RunState::Ready(index);
        }
    }

    /// Cancel at a step boundary. Previously completed steps remain recorded by the host.
    pub fn cancel(&mut self) {
        if matches!(self.state, RunState::Ready(_) | RunState::Paused(_)) {
            self.state = RunState::Cancelled;
        }
    }

    /// Dispatch one step. A handler error stops the run and is returned intact.
    /// Paused and terminal runs dispatch no work.
    pub fn step<H: StepHandler>(&mut self, handler: &mut H) -> Result<RunState, H::Error> {
        let RunState::Ready(position) = self.state else {
            return Ok(self.state);
        };
        // Leave the run terminal even if a caller catches a handler panic.
        self.state = RunState::Failed;
        let workflow = self.graph.workflow;
        let next = match self.graph.nodes[position] {
            Node::Condition {
                index,
                on_match,
                on_miss,
            } => {
                if handler.evaluate(&workflow.conditions[index])? {
                    on_match
                } else {
                    on_miss
                }
            }
            Node::Action { index, next } => {
                handler.act(&workflow.actions[index])?;
                next
            }
        };
        self.state = match next {
            Next::Node(index) => RunState::Ready(index),
            Next::Complete => RunState::Completed,
            Next::Skip => RunState::Skipped,
        };
        Ok(self.state)
    }
}

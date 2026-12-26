//! Native HTTPS boundary. Activation codes never appear in process arguments or URLs.
use super::*;
use serde_json::{Value, json};
use std::process::{Command, Stdio};
use std::time::Duration;

pub fn server() -> Option<&'static str> {
    let origin = option_env!("FILEWORKS_LICENSE_SERVER")?;
    let host = origin.strip_prefix("https://")?;
    (!host.is_empty()
        && host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b".-".contains(&b)))
    .then_some(origin)
}

pub(super) fn post(route: &str, body: Value) -> Result<String, &'static str> {
    integrity::check()?;
    let url = format!("{}/v1/{route}", server().ok_or("setup")?);
    let mut cmd = Command::new(crate::core::update::github::curl().map_err(|_| "network")?);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    let mut child = cmd
        .args([
            "-q",
            "--silent",
            "--proto",
            "=https",
            "--max-time",
            "10",
            "--max-filesize",
            "4096",
            "--header",
            "Content-Type: application/json",
            "--data-binary",
            "@-",
            "--write-out",
            "\n%{http_code}",
            "--url",
            &url,
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "network")?;
    let written = child
        .stdin
        .take()
        .ok_or("network")?
        .write_all(body.to_string().as_bytes());
    let out = child.wait_with_output().map_err(|_| "network")?;
    if written.is_err() || !out.status.success() || out.stdout.len() > 4100 {
        return Err("network");
    }
    let response = std::str::from_utf8(&out.stdout).map_err(|_| INVALID)?;
    match response.rsplit_once('\n') {
        Some((result, "200")) => Ok(result.into()),
        Some((_, "429")) => Err("limit"),
        Some((_, "400")) => Err("refused"),
        _ => Err("network"),
    }
}

pub fn refresh(force: bool) -> Result<(), &'static str> {
    if server().is_none() {
        return Ok(());
    }
    let beta_result = beta::refresh(force);
    if beta::until().is_some() {
        return beta_result;
    }
    let Ok(receipt) = read_token() else {
        return beta_result;
    };
    let key = KEY.ok_or("setup")?;
    let device = device()?;
    let old = verify(&receipt, &device, key)?;
    if old.plan == Plan::Free {
        return Ok(());
    }
    let stamp = path()?.with_file_name(format!("checked-{}", old.id));
    if !force
        && fs::metadata(&stamp)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|m| m.elapsed().ok())
            .is_some_and(|d| d < Duration::from_secs(86400))
    {
        return Ok(());
    }
    let response = post("refresh", json!({"receipt":receipt}))?;
    let value: Value = serde_json::from_str(&response).map_err(|_| INVALID)?;
    let next = value["receipt"].as_str().ok_or(INVALID)?;
    let new = verify(next, &device, key)?;
    if old.id != new.id {
        return Err(INVALID);
    }
    check_revision(&old, &new)?;
    install_checked(next, Some(&receipt))?;
    if let Some(dir) = stamp.parent()
        && let Ok(tmp) = tempfile::NamedTempFile::new_in(dir)
    {
        let _ = tmp.persist(stamp);
    }
    Ok(())
}

pub fn manage(action: &str, input: &str, retire: Option<String>) -> Result<Value, &'static str> {
    if input.len() > 80 || retire.as_ref().is_some_and(|s| s.len() != 16) {
        return Err("refused");
    }
    match action {
        "activate" => {
            let token = post("activate", json!({"code":input,"device":device()?}))?;
            if verify(&token, &device()?, KEY.ok_or("setup")?)?.plan == Plan::Free {
                return Err("refused");
            }
            install(&token)?;
            Ok(json!({"plan":status()}))
        }
        "request" | "devices" | "recover" => {
            let body = if action == "request" {
                json!({"transaction":input})
            } else {
                json!({"proof":input,"retire":retire})
            };
            let response = post(action, body)?;
            if action == "recover" {
                let _ = refresh(true);
            }
            serde_json::from_str(&response).map_err(|_| INVALID)
        }
        _ => Err("refused"),
    }
}

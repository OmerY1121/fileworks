//! Versioned local terms record. No acceptance event is uploaded.
use fileworks::license::{self, online};
use serde_json::{Value, json};
use std::io::Write;
use std::time::{SystemTime, UNIX_EPOCH};
use tauri::Manager;

const TERMS: &str = "0.10.5-beta.85f5e01dcc53";

#[tauri::command]
pub async fn license_portal(
    window: tauri::WebviewWindow,
    action: String,
    input: String,
    retire: Option<String>,
) -> Result<Value, String> {
    if window.label() != "main" {
        return Err("denied".into());
    }
    let dir = window
        .app_handle()
        .path()
        .app_local_data_dir()
        .map_err(|_| "storage")?;
    let record = dir.join("terms-acceptance.json");
    let saved = std::fs::File::open(&record)
        .and_then(|file| {
            use std::io::Read;
            let mut data = Vec::new();
            file.take(4097).read_to_end(&mut data)?;
            Ok(data)
        })
        .ok()
        .filter(|s| s.len() <= 4096)
        .and_then(|s| serde_json::from_slice::<Value>(&s).ok())
        .filter(|obj| obj["version"] == TERMS && obj["accepted"] == true && obj["time"].is_u64());
    if action == "notices" {
        return Ok(json!(include_str!("../../ui/dependencies.txt")));
    }
    if action == "info" {
        return Ok(
            json!({"version":TERMS,"record":saved,"plan":license::status(),"paidUntil":license::paid_until(),
            "device":license::device().ok().map(|id|id[..16].to_owned()),
            "server":online::server(),"betaEnd":license::beta::end(),"betaUntil":license::beta::until(),"integrity":option_env!("FILEWORKS_INTEGRITY_PUBLIC_KEY").is_some()}),
        );
    }
    if action == "decline" {
        window.app_handle().exit(0);
        return Ok(Value::Null);
    }
    if action == "accept" && matches!(input.as_str(), "tr" | "en") {
        let time = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| "clock")?
            .as_secs();
        let receipt = json!({"version":TERMS,"accepted":true,"locale":input,"time":time,"build":fileworks::VERSION});
        std::fs::create_dir_all(&dir).map_err(|_| "storage")?;
        let mut file = tempfile::NamedTempFile::new_in(&dir).map_err(|_| "storage")?;
        file.write_all(receipt.to_string().as_bytes())
            .map_err(|_| "storage")?;
        file.as_file().sync_all().map_err(|_| "storage")?;
        file.persist(&record).map_err(|_| "storage")?;
        return Ok(receipt);
    }
    if saved.is_none()
        || (license::status() == "Beta" && !matches!(action.as_str(), "sync" | "refresh"))
    {
        return Err("denied".into());
    }
    tauri::async_runtime::spawn_blocking(move || -> Result<Value, String> {
        match action.as_str() {
            "sync" | "refresh" => {
                online::refresh(action == "refresh")?;
                Ok(json!({"plan":license::status(),"paidUntil":license::paid_until(),"betaUntil":license::beta::until()}))
            }
            "install" => {
                license::install(input.trim())?;
                Ok(json!({"plan":license::status(),"paidUntil":license::paid_until()}))
            }
            _ => online::manage(&action, input.trim(), retire).map_err(str::to_owned),
        }
    })
    .await
    .map_err(|_| "service".to_string())?
}

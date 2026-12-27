//! Read-only handshake with a local OpenAI-compatible endpoint.
//! No model inference, authorization header, filesystem cache or mail data.
use anyhow::Result;
use serde_json::json;

fn main() -> Result<()> {
    let base = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "http://127.0.0.1:3425/v1".into());
    let url = mailgull::native::validate_local(&base)?;
    let list = mailgull::ai::models(url.as_str(), "")?;
    let report = json!({"host":url.host_str(),"port":url.port_or_known_default(),"method":"GET",
        "resource":"models","count":list.len(),"email_content_sent":false,"inference_requested":false,"on_device_inference_verified":false});
    std::fs::create_dir_all("reports")?;
    std::fs::write(
        "reports/local-models.json",
        serde_json::to_string_pretty(&report)?,
    )?;
    println!("{report}");
    Ok(())
}

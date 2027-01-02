//! Model isteğinin gönderilmesi.

use super::*;

/// Model isteğini gönderir; yerel motor model yüklerken bekler.
pub(super) async fn open_stream(
    state_bg: &Arc<AppState>,
    job_bg: &Arc<StreamJob>,
    backend_base: &str,
    cloud_provider: Option<&minus_agent::cloud::CloudProviderConfig>,
    llama_payload: &Value,
) -> Result<minus_agent::cloud::ChatByteStream, (u16, String)> {
    let push = |b: Bytes| push_sse_event(job_bg, b);
    if let Some(cfg) = cloud_provider {
        minus_agent::cloud::send_cloud_chat_stream(&state_bg.http, cfg, llama_payload)
            .await
            .map_err(|e| (e.status.unwrap_or(502), e.message))
    } else {
        let wait_start = std::time::Instant::now();
        let mut last_ka = std::time::Instant::now();
        loop {
            match send_llama_chat_stream(&state_bg.http, backend_base, llama_payload).await {
                Ok(resp) if resp.status().is_success() => {
                    let s: minus_agent::cloud::ChatByteStream = Box::pin(resp.bytes_stream());
                    break Ok(s);
                }
                Ok(resp) => {
                    let code = resp.status().as_u16();
                    let txt = resp.text().await.unwrap_or_default();
                    if is_model_loading_error(code, &txt)
                        && wait_start.elapsed() < Duration::from_secs(180)
                    {
                        if last_ka.elapsed() >= Duration::from_secs(4) {
                            push(Bytes::from_static(b": keepalive\n\n"));
                            last_ka = std::time::Instant::now();
                        }
                        tokio::time::sleep(Duration::from_millis(800)).await;
                        continue;
                    }
                    break Err((code, txt));
                }
                Err(e) => {
                    if is_local_model_booting(state_bg)
                        && wait_start.elapsed() < Duration::from_secs(180)
                    {
                        if last_ka.elapsed() >= Duration::from_secs(4) {
                            push(Bytes::from_static(b": keepalive\n\n"));
                            last_ka = std::time::Instant::now();
                        }
                        tokio::time::sleep(Duration::from_millis(800)).await;
                        continue;
                    }
                    break Err((502, e));
                }
            }
        }
    }
}

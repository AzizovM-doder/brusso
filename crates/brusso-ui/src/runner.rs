//! Runs HTTP exchanges on a Tokio runtime, outside GPUI's own executor.

use std::future::Future;
use std::pin::Pin;
use std::sync::OnceLock;
use std::task::{Context, Poll};

use brusso_http::{Client, Request, Response};
use tokio::runtime::Runtime;
use tokio::task::JoinHandle;

fn runtime() -> std::io::Result<&'static Runtime> {
    static RUNTIME: OnceLock<Runtime> = OnceLock::new();
    if let Some(runtime) = RUNTIME.get() {
        return Ok(runtime);
    }
    // One thread is plenty for a desktop client.
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .thread_name("brusso-http")
        .enable_all()
        .build()?;
    Ok(RUNTIME.get_or_init(|| runtime))
}

/// A request on its way. It can be awaited from any executor, and dropping it
/// cancels the exchange.
pub struct InFlight(JoinHandle<Result<Response, String>>);

impl Future for InFlight {
    type Output = Result<Response, String>;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        Pin::new(&mut self.0)
            .poll(cx)
            .map(|joined| joined.unwrap_or_else(|e| Err(format!("request failed: {e}"))))
    }
}

impl Drop for InFlight {
    fn drop(&mut self) {
        self.0.abort();
    }
}

pub fn send(client: Client, request: Request) -> Result<InFlight, String> {
    let runtime = runtime().map_err(|e| format!("cannot start the HTTP runtime: {e}"))?;
    Ok(InFlight(runtime.spawn(async move {
        client.send(&request).await.map_err(|e| e.to_string())
    })))
}

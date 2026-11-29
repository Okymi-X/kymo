//! Process shutdown as seen by long-lived responses. Live streams (notices, scoreboards) end as
//! soon as shutdown begins, so a graceful stop does not wait for every open browser tab.

use std::future::Future;
use std::pin::Pin;
use std::sync::OnceLock;
use std::task::{Context, Poll};

use futures_core::Stream;
use tokio::sync::watch;

fn sender() -> &'static watch::Sender<bool> {
    static SENDER: OnceLock<watch::Sender<bool>> = OnceLock::new();
    SENDER.get_or_init(|| watch::channel(false).0)
}

/// Marks the process as stopping; every stream wrapped by [`until_shutdown`] ends.
pub fn begin() {
    sender().send_replace(true);
}

/// Resolves once shutdown has begun (at once if it already has).
pub async fn begun() {
    let mut rx = sender().subscribe();
    let _ = rx.wait_for(|stopping| *stopping).await;
}

/// A stream that ends when shutdown begins.
pub struct UntilShutdown<S> {
    inner: Pin<Box<S>>,
    stop: Pin<Box<dyn Future<Output = ()> + Send>>,
}

pub fn until_shutdown<S: Stream>(inner: S) -> UntilShutdown<S> {
    UntilShutdown {
        inner: Box::pin(inner),
        stop: Box::pin(begun()),
    }
}

impl<S: Stream> Stream for UntilShutdown<S> {
    type Item = S::Item;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<S::Item>> {
        if self.stop.as_mut().poll(cx).is_ready() {
            return Poll::Ready(None);
        }
        self.inner.as_mut().poll_next(cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio_stream::StreamExt;

    #[tokio::test]
    async fn a_wrapped_stream_ends_when_shutdown_begins() {
        let mut s = until_shutdown(tokio_stream::pending::<u8>());
        let waiting = tokio::time::timeout(std::time::Duration::from_millis(50), s.next()).await;
        assert!(waiting.is_err(), "still open before shutdown");
        begin();
        let ended = tokio::time::timeout(std::time::Duration::from_secs(1), s.next()).await;
        assert_eq!(ended.ok(), Some(None), "ends once shutdown begins");
    }
}

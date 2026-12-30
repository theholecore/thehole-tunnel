use crate::{
    state::{Ctx, WAIT},
    stream,
};
use anyhow::Result;
use bytes::{Buf, Bytes};
use futures_util::{Sink, Stream};
use std::{
    io,
    pin::Pin,
    task::{Context, Poll, ready},
};
use tokio::{
    io::{AsyncRead, AsyncWrite, ReadBuf},
    net::TcpStream,
    time::timeout,
};
use tokio_rustls::TlsStream;
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::{
    accept_async_with_config, client_async_with_config,
    tungstenite::{Message, protocol::WebSocketConfig},
};

pub async fn serve(
    ctx: Ctx,
    tls: Box<TlsStream<TcpStream>>,
    pool: Option<crate::pool::Pool>,
) -> Result<()> {
    let conf = WebSocketConfig::default()
        .read_buffer_size(ctx.chunk)
        .write_buffer_size(16384)
        .max_write_buffer_size(256 * 1024)
        .max_message_size(Some(128 * 1024))
        .max_frame_size(Some(128 * 1024));
    let ws = if ctx.plan.server() {
        timeout(WAIT, accept_async_with_config(*tls, Some(conf))).await??
    } else {
        timeout(
            WAIT,
            client_async_with_config("wss://tunnel.internal/", *tls, Some(conf)),
        )
        .await??
        .0
    };
    let io = Frames {
        ws,
        tail: Bytes::new(),
        limit: ctx.chunk,
    };
    stream::h2(ctx, io, pool).await
}

struct Frames {
    ws: WebSocketStream<TlsStream<TcpStream>>,
    tail: Bytes,
    limit: usize,
}
impl AsyncRead for Frames {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        if buf.remaining() == 0 {
            return Poll::Ready(Ok(()));
        }
        while self.tail.is_empty() {
            match ready!(Pin::new(&mut self.ws).poll_next(cx)) {
                Some(Ok(Message::Binary(data))) => self.tail = data,
                Some(Ok(Message::Ping(_) | Message::Pong(_))) => continue,
                None | Some(Ok(Message::Close(_))) => return Poll::Ready(Ok(())),
                Some(Err(e)) => return Poll::Ready(Err(io::Error::other(e))),
                _ => {
                    return Poll::Ready(Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "expected binary websocket frame",
                    )));
                }
            }
        }
        let count = buf.remaining().min(self.tail.len());
        buf.put_slice(&self.tail[..count]);
        self.tail.advance(count);
        Poll::Ready(Ok(()))
    }
}
impl AsyncWrite for Frames {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        let n = buf.len().min(self.limit);
        if n == 0 {
            return Poll::Ready(Ok(0));
        }
        ready!(Pin::new(&mut self.ws).poll_ready(cx)).map_err(io::Error::other)?;
        Pin::new(&mut self.ws)
            .start_send(Message::Binary(Bytes::copy_from_slice(&buf[..n])))
            .map_err(io::Error::other)?;
        Poll::Ready(Ok(n))
    }
    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.ws)
            .poll_flush(cx)
            .map_err(io::Error::other)
    }
    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.ws)
            .poll_close(cx)
            .map_err(io::Error::other)
    }
}

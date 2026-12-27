//! Keeps a refusal's words from ending the session.
//!
//! Servers written in Go (`github.com/pkg/sftp`, `statusFromError`) repeat the path in an
//! `SSH_FXP_STATUS` message, so a name that isn't UTF-8 comes back inside it.
//! `openssh-sftp-protocol` 0.26.1 takes NAMES as bytes, but still reads that message strictly,
//! and one bad byte ends its read task and the session with it. Asking about a free name is what
//! every copy does first, so without this no such file ever lands on such a server.
//!
//! [`ReadableRefusals`] sits between the channel and the engine and turns each byte of a status
//! packet's text that isn't UTF-8 into a `?`. The length stays, so the framing does. ❗ Only the
//! words: the id and the code are what the app acts on, and nothing else is touched.

use std::io;
use std::pin::Pin;
use std::task::{Context, Poll, ready};

use tokio::io::{AsyncRead, ReadBuf};

const SSH_FXP_STATUS: u8 = 101;
/// A packet's length and its type. The length counts the type.
const HEADER: usize = 5;
/// The most status text held back to be read whole. A longer one goes through as it came.
const MOST_HELD: usize = 64 * 1024;

/// The server's side of the channel, with every refusal's text readable.
pub(super) struct ReadableRefusals<R> {
    inner: R,
    at: At,
}

/// Where in the packet stream the next byte is.
enum At {
    Header {
        bytes: [u8; HEADER],
        got: usize,
    },
    /// Inside a packet that goes through as it is, with this many bytes left.
    Through(usize),
    /// Inside a status packet cut off by the end of a read: its body, filled up to `got`.
    Cut {
        body: Vec<u8>,
        got: usize,
    },
    /// That body, whole and readable, handed out up to `given`.
    Whole {
        body: Vec<u8>,
        given: usize,
    },
}

const NEXT_PACKET: At = At::Header {
    bytes: [0; HEADER],
    got: 0,
};

impl<R> ReadableRefusals<R> {
    pub(super) fn new(inner: R) -> Self {
        Self { inner, at: NEXT_PACKET }
    }

    /// Walks bytes just read, and answers how many of them can go to the engine. The rest are the
    /// start of a status packet's body, kept here.
    fn walk(&mut self, fresh: &mut [u8]) -> usize {
        let mut done = 0;
        while done < fresh.len() {
            let left = fresh.len() - done;
            match &mut self.at {
                At::Header { bytes, got } => {
                    let take = left.min(HEADER - *got);
                    bytes[*got..*got + take].copy_from_slice(&fresh[done..done + take]);
                    *got += take;
                    done += take;
                    if *got < HEADER {
                        continue;
                    }
                    let [a, b, c, d, kind] = *bytes;
                    let body = (u32::from_be_bytes([a, b, c, d]) as usize).saturating_sub(1);
                    let left = fresh.len() - done;
                    if kind != SSH_FXP_STATUS || body > MOST_HELD {
                        self.at = At::Through(body);
                    } else if body <= left {
                        make_readable(&mut fresh[done..done + body]);
                        done += body;
                        self.at = NEXT_PACKET;
                    } else {
                        let mut held = vec![0; body];
                        held[..left].copy_from_slice(&fresh[done..]);
                        self.at = At::Cut { body: held, got: left };
                        return done;
                    }
                }
                At::Through(rest) => {
                    let take = left.min(*rest);
                    *rest -= take;
                    done += take;
                    if *rest == 0 {
                        self.at = NEXT_PACKET;
                    }
                }
                At::Cut { .. } | At::Whole { .. } => unreachable!("a held body is read by itself"),
            }
        }
        done
    }
}

impl<R: AsyncRead + Unpin> AsyncRead for ReadableRefusals<R> {
    fn poll_read(self: Pin<&mut Self>, cx: &mut Context<'_>, out: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        if out.remaining() == 0 {
            return Poll::Ready(Ok(()));
        }
        loop {
            match &mut this.at {
                At::Whole { body, given } => {
                    let take = out.remaining().min(body.len() - *given);
                    out.put_slice(&body[*given..*given + take]);
                    *given += take;
                    if *given == body.len() {
                        this.at = NEXT_PACKET;
                    }
                    return Poll::Ready(Ok(()));
                }
                At::Cut { body, got } => {
                    // ❗ No further than this body: what follows it is the next packet's.
                    let mut rest = ReadBuf::new(&mut body[*got..]);
                    ready!(Pin::new(&mut this.inner).poll_read(cx, &mut rest))?;
                    let read = rest.filled().len();
                    if read == 0 {
                        // The server hung up inside a packet, which is the end for the engine too.
                        return Poll::Ready(Ok(()));
                    }
                    *got += read;
                    if *got == body.len() {
                        make_readable(body);
                        this.at = At::Whole {
                            body: std::mem::take(body),
                            given: 0,
                        };
                    }
                }
                At::Header { .. } | At::Through(_) => {
                    let before = out.filled().len();
                    ready!(Pin::new(&mut this.inner).poll_read(cx, out))?;
                    if out.filled().len() == before {
                        return Poll::Ready(Ok(()));
                    }
                    let passed = this.walk(&mut out.filled_mut()[before..]);
                    if passed > 0 {
                        out.set_filled(before + passed);
                        return Poll::Ready(Ok(()));
                    }
                    // All of it is held, and an empty answer would read as the end.
                    out.set_filled(before);
                }
            }
        }
    }
}

/// Makes the texts of a status packet's `body` (its id and code, then the message and its
/// language, each behind its length) UTF-8. A body that isn't built like that stays as it is.
fn make_readable(body: &mut [u8]) {
    let mut rest = body.get_mut(8..).unwrap_or_default();
    while let Some((len, after)) = rest.split_first_chunk_mut::<4>() {
        let len = u32::from_be_bytes(*len) as usize;
        let Some((mut text, next)) = after.split_at_mut_checked(len) else {
            return;
        };
        while let Err(error) = std::str::from_utf8(text) {
            let start = error.valid_up_to();
            let end = error.error_len().map_or(text.len(), |bad| start + bad);
            text[start..end].fill(b'?');
            text = &mut text[end..];
        }
        rest = next;
    }
}

#[cfg(test)]
#[path = "refusal_text_test.rs"]
mod refusal_text_test;

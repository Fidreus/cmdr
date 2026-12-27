use std::pin::Pin;
use std::task::{Context, Poll};

use tokio::io::{AsyncRead, AsyncReadExt, ReadBuf};

use super::ReadableRefusals;

/// Hands `bytes` out `most` at a time, the way a channel cuts packets wherever it likes.
struct InPieces {
    bytes: Vec<u8>,
    at: usize,
    most: usize,
}

impl AsyncRead for InPieces {
    fn poll_read(mut self: Pin<&mut Self>, _: &mut Context<'_>, out: &mut ReadBuf<'_>) -> Poll<std::io::Result<()>> {
        let take = self.most.min(out.remaining()).min(self.bytes.len() - self.at);
        out.put_slice(&self.bytes[self.at..self.at + take]);
        self.at += take;
        Poll::Ready(Ok(()))
    }
}

fn packet(kind: u8, body: &[u8]) -> Vec<u8> {
    let len = u32::try_from(body.len() + 1).expect("short").to_be_bytes();
    [&len[..], &[kind], body].concat()
}

fn text(bytes: &[u8]) -> Vec<u8> {
    [&u32::try_from(bytes.len()).expect("short").to_be_bytes()[..], bytes].concat()
}

fn status(message: &[u8]) -> Vec<u8> {
    // The id and the code hold bytes no text could, and have to come through.
    let body = [&[0xFF, 0xFE, 0, 7, 0, 0, 0, 2][..], &text(message), &text(b"en")].concat();
    packet(101, &body)
}

async fn read_through(bytes: Vec<u8>, most: usize, buffer: usize) -> Vec<u8> {
    let mut reader = ReadableRefusals::new(InPieces { bytes, at: 0, most });
    let (mut read, mut piece) = (Vec::new(), vec![0; buffer]);
    loop {
        match reader.read(&mut piece).await.expect("reads") {
            0 => return read,
            got => read.extend_from_slice(&piece[..got]),
        }
    }
}

/// Wherever the stream is cut and however small the engine's buffer, only a refusal's bad bytes
/// change. A file's bytes that look like one don't.
#[tokio::test]
async fn only_a_refusals_unreadable_bytes_change_wherever_the_stream_is_cut() {
    // Longer than 127 bytes, so its length holds a byte that isn't ASCII.
    let long = [
        &b"open /srv/caf\xE9.txt: na\xC3\xAFve, "[..],
        &[b'x'; 150],
        b" \xE2\x82",
    ]
    .concat();
    let long_readable = [&b"open /srv/caf?.txt: na\xC3\xAFve, "[..], &[b'x'; 150], b" ??"].concat();
    let data = packet(103, &[&[0, 0, 0, 9][..], &text(&status(b"\xE9"))].concat());
    let names = packet(104, &[&[0, 0, 0, 3, 0, 0, 0, 1][..], &text(b"caf\xE9")].concat());
    let sent = [&status(&long)[..], &data, &status(b"plain"), &names, &status(b"\xE9")].concat();
    let expected = [
        &status(&long_readable)[..],
        &data,
        &status(b"plain"),
        &names,
        &status(b"?"),
    ]
    .concat();

    for most in 1..=sent.len() {
        for buffer in [1, 7, 4096] {
            let read = read_through(sent.clone(), most, buffer).await;
            assert!(read == expected, "cut every {most} bytes, read {buffer} at a time");
        }
    }
}

/// A packet that isn't built as it says it is goes to the engine as it came, and one cut off by
/// a hangup ends the stream.
#[tokio::test]
async fn a_malformed_or_cut_off_refusal_neither_panics_nor_hangs() {
    for body in [&b""[..], b"\x00\x00", b"\0\0\0\x01\0\0\0\x02\xFF\xFF\xFF\xFF\xE9"] {
        let sent = packet(101, body);
        assert_eq!(read_through(sent.clone(), 3, 64).await, sent);
    }
    assert_eq!(read_through(vec![0, 0, 0, 0, 101], 5, 64).await, vec![0, 0, 0, 0, 101]);

    let mut cut_off = status(b"caf\xE9.txt");
    cut_off.truncate(cut_off.len() - 4);
    assert!(read_through(cut_off, 6, 64).await.len() < 12);
}

//! Bounded JSON-line exchange with one outstanding request per simulation worker.
use anyhow::{Context, Result, bail, ensure};
use serde_json::Value;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::time::Duration;

const MAX_REQUEST: usize = 64 * 1024 * 1024;
const MAX_REPLY: usize = 16 * 1024 * 1024;

fn frame(reader: &mut impl BufRead, limit: usize) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    reader
        .take(limit as u64 + 1)
        .read_until(b'\n', &mut bytes)?;
    if bytes.len() > limit {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "worker reply exceeds size limit",
        ));
    }
    if bytes.pop() != Some(b'\n') {
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "worker closed before completing a reply",
        ));
    }
    Ok(bytes)
}

pub struct Worker {
    name: String,
    child: Child,
    requests: SyncSender<Vec<u8>>,
    replies: Receiver<io::Result<Vec<u8>>>,
}

impl Worker {
    pub fn start(name: &str, command: &mut Command) -> Result<Self> {
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .with_context(|| format!("start {name}"))?;
        let mut input = child.stdin.take().context("missing worker stdin")?;
        let stdout = child.stdout.take().context("missing worker stdout")?;
        let (requests, outgoing) = sync_channel::<Vec<u8>>(1);
        let (messages, replies) = sync_channel(1);
        let errors = messages.clone();
        std::thread::spawn(move || {
            for request in outgoing {
                if let Err(error) = input.write_all(&request).and_then(|_| input.flush()) {
                    let _ = errors.send(Err(error));
                    break;
                }
            }
        });
        std::thread::spawn(move || {
            let mut reader = BufReader::new(stdout);
            loop {
                let reply = frame(&mut reader, MAX_REPLY);
                let failed = reply.is_err();
                if messages.send(reply).is_err() || failed {
                    break;
                }
            }
        });
        Ok(Self {
            name: name.into(),
            child,
            requests,
            replies,
        })
    }
    pub fn request(&mut self, message: Value) -> Result<Value> {
        let mut bytes = serde_json::to_vec(&message)?;
        ensure!(
            bytes.len() < MAX_REQUEST,
            "{} request exceeds size limit",
            self.name
        );
        bytes.push(b'\n');
        self.requests
            .try_send(bytes)
            .map_err(|_| anyhow::anyhow!("{} worker input is unavailable", self.name))?;
        let result = self
            .replies
            .recv_timeout(Duration::from_secs(120))
            .with_context(|| format!("{} exited or timed out", self.name))
            .and_then(|reply| reply.with_context(|| format!("read {} reply", self.name)))
            .and_then(|bytes| {
                serde_json::from_slice::<Value>(&bytes)
                    .with_context(|| format!("invalid reply from {}", self.name))
            });
        let value = match result {
            Ok(value) => value,
            Err(error) => {
                let _ = self.child.kill();
                return Err(error);
            }
        };
        if let Some(error) = value["error"].as_str() {
            bail!("{}: {error}", self.name);
        }
        Ok(value)
    }
}
impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn worker_frames_are_bounded_and_require_a_terminator() {
        let mut input = &b"{}\nfalse\n"[..];
        assert_eq!(frame(&mut input, 3).unwrap(), b"{}");
        assert_eq!(
            frame(&mut input, 3).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
        assert_eq!(
            frame(&mut &b"{}"[..], 8).unwrap_err().kind(),
            io::ErrorKind::UnexpectedEof
        );
    }
}

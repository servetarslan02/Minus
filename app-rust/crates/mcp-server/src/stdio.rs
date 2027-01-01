//! `Minus.exe mcp-stdio`: satır başına bir JSON-RPC iletisi alan ve yanıtlayan döngü.

use crate::{handle_mcp_jsonrpc_full, server::error_reply};
use minus_rag::RagStore;
use serde_json::Value;
use std::io::{self, BufRead, Read, Write};
use std::path::Path;

const MAX_LINE_BYTES: u64 = 4 * 1024 * 1024;

pub fn run_mcp_stdio_loop_full(data_dir: &Path, memory_db: &Path, notes_dir: &Path, skills_dir: &Path, rag: &RagStore) {
    let answer = |request: &Value| handle_mcp_jsonrpc_full(request, data_dir, memory_db, notes_dir, skills_dir, rag);
    // Okuma ya da yazma hatası istemcinin gittiğini gösterir; yapılacak başka iş kalmaz.
    let _ = serve(io::stdin().lock(), io::stdout().lock(), answer);
}

fn serve(mut reader: impl BufRead, mut writer: impl Write, answer: impl Fn(&Value) -> Value) -> io::Result<()> {
    let mut line = Vec::new();
    loop {
        line.clear();
        if (&mut reader).take(MAX_LINE_BYTES + 1).read_until(b'\n', &mut line)? == 0 {
            return Ok(());
        }
        let reply = if line.len() as u64 > MAX_LINE_BYTES {
            if !line.ends_with(b"\n") {
                skip_line(&mut reader)?;
            }
            error_reply(Value::Null, -32600, "İstek satırı 4 MB sınırını aşıyor.")
        } else if line.iter().all(u8::is_ascii_whitespace) {
            continue;
        } else {
            match serde_json::from_slice::<Value>(&line) {
                // Bildirim yanıtlanmaz.
                Ok(request) if request.is_object() && request.get("id").is_none() => continue,
                Ok(request) => answer(&request),
                Err(e) => error_reply(Value::Null, -32700, &format!("Geçersiz JSON: {e}")),
            }
        };
        writeln!(writer, "{reply}")?;
        writer.flush()?;
    }
}

/// Satırın kalanını belleğe almadan atlar.
fn skip_line(reader: &mut impl BufRead) -> io::Result<()> {
    loop {
        let chunk = reader.fill_buf()?;
        let (used, done) = match chunk.iter().position(|b| *b == b'\n') {
            Some(end) => (end + 1, true),
            None => (chunk.len(), chunk.is_empty()),
        };
        reader.consume(used);
        if done {
            return Ok(());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn run(input: &[u8]) -> Vec<Value> {
        let mut out = Vec::new();
        serve(input, &mut out, |r| json!({ "jsonrpc": "2.0", "id": r["id"], "result": {} })).unwrap();
        String::from_utf8(out).unwrap().lines().map(|l| serde_json::from_str(l).unwrap()).collect()
    }

    #[test]
    fn bad_lines_get_an_error_and_the_loop_goes_on() {
        let mut input = b"\xff\xfe\xfd\n\n{yarim\n".to_vec();
        input.extend(vec![b'a'; MAX_LINE_BYTES as usize * 2]);
        input.extend(b"\n{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}\r\n{\"jsonrpc\":\"2.0\",\"id\":42,\"method\":\"ping\"}");
        let replies = run(&input);
        assert_eq!(replies.iter().map(|r| r["error"]["code"].as_i64()).collect::<Vec<_>>(), [Some(-32700), Some(-32700), Some(-32600), None]);
        assert_eq!(replies[3]["id"], 42);
    }

    #[test]
    fn a_closed_pipe_ends_the_loop() {
        struct Closed;
        impl Write for Closed {
            fn write(&mut self, _: &[u8]) -> io::Result<usize> {
                Err(io::ErrorKind::BrokenPipe.into())
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        let input = b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"ping\"}\n";
        assert!(serve(&input.repeat(2)[..], Closed, |_| Value::Null).is_err());
    }
}

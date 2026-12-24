//! Streaming transcript reader shared by paging and search. A single decoder
//! per adapter keeps ordinals, reasoning attachment and paging identical.
use super::SessionMessage;
use serde_json::Value;
use std::io::{BufRead, BufReader};
use std::path::Path;

pub(super) type Visitor<'a> = dyn FnMut(SessionMessage) -> Result<bool, String> + 'a;

pub(super) fn strip_bom(line: &str) -> &str {
    line.strip_prefix('\u{feff}').unwrap_or(line)
}

pub(super) fn visit(
    path: &Path,
    mut parse: impl FnMut(&Value) -> Option<SessionMessage>,
    emit: &mut Visitor<'_>,
) -> Result<(), String> {
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut reader = BufReader::new(file);
    let mut buf = Vec::new();
    loop {
        buf.clear();
        let read = reader.read_until(b'\n', &mut buf).map_err(|e| e.to_string())?;
        if read == 0 {
            break;
        }
        // Tolerate Windows CP936/non-UTF-8 bytes and UTF-8 BOM on line 1.
        let line = String::from_utf8_lossy(&buf);
        let line = strip_bom(line.trim_end_matches(['\r', '\n']));
        // A live transcript may end in an incomplete record.
        let Ok(value) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        if let Some(message) = parse(&value) {
            if emit(message)? {
                break;
            }
        }
    }
    Ok(())
}

pub(super) fn page(
    offset: usize,
    limit: usize,
    read: impl FnOnce(&mut Visitor<'_>) -> Result<(), String>,
) -> Result<Vec<SessionMessage>, String> {
    let mut messages = Vec::new();
    let mut index = 0;
    read(&mut |message| {
        if index >= offset {
            messages.push(message);
        }
        index += 1;
        Ok(messages.len() >= limit.max(1))
    })?;
    Ok(messages)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn page_and_search_share_indices_and_stop_early() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("messages");
        std::fs::write(&path, "null\nbad\n1\n2\n3\n4\n").unwrap();
        let mut seen = 0;
        let page = page(1, 2, |emit| {
            visit(
                &path,
                |row| {
                    seen += 1;
                    Some(SessionMessage::new("user", row.as_i64()?.to_string(), 1))
                },
                emit,
            )
        })
        .unwrap();
        assert_eq!(seen, 4);
        assert_eq!(page[0].content, "2");
        assert_eq!(page[1].content, "3");
        assert_eq!(
            visit(
                &path,
                |_| Some(SessionMessage::new("user", "", 0)),
                &mut |_| Err("cancel".into())
            )
            .unwrap_err(),
            "cancel"
        );
    }

    #[test]
    fn tolerates_utf8_bom_crlf_and_invalid_utf8_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("win.jsonl");
        let mut raw = Vec::new();
        raw.extend_from_slice(b"\xef\xbb\xbf{\"n\":1}\r\n");
        raw.extend_from_slice(b"bad-\xff-\xfe\r\n");
        raw.extend_from_slice(b"{\"n\":2}\r\n");
        std::fs::write(&path, raw).unwrap();
        let rows = page(0, 10, |emit| {
            visit(
                &path,
                |row| Some(SessionMessage::new("user", row["n"].as_i64()?.to_string(), 1)),
                emit,
            )
        })
        .unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].content, "1");
        assert_eq!(rows[1].content, "2");
    }
}

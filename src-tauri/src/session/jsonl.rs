//! Streaming transcript reader shared by paging and search. A single decoder
//! per adapter keeps ordinals, reasoning attachment and paging identical.
use super::SessionMessage;
use serde_json::Value;
use std::io::{BufRead, BufReader};
use std::path::Path;

pub(super) type Visitor<'a> = dyn FnMut(SessionMessage) -> Result<bool, String> + 'a;

pub(super) fn visit(
    path: &Path,
    mut parse: impl FnMut(&Value) -> Option<SessionMessage>,
    emit: &mut Visitor<'_>,
) -> Result<(), String> {
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    for line in BufReader::new(file).lines() {
        let line = line.map_err(|e| e.to_string())?;
        // A live transcript may end in an incomplete record.
        let Ok(value) = serde_json::from_str::<Value>(&line) else {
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
}

//! Session search keeps only short, addressable excerpts. The ordinal is the
//! raw message index, before the UI folds consecutive assistant messages.
use super::models::{SessionMessage, SessionMessageStats, SessionSummary};
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicU64, Ordering};

static GENERATION: AtomicU64 = AtomicU64::new(0);
const GROUPS: usize = 40;

pub fn cancel() -> u64 {
    GENERATION.fetch_add(1, Ordering::Relaxed) + 1
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Options {
    pub path_filter: String,
    pub role: String,
    pub days: u32,
    pub extras: bool,
    pub titles_only: bool,
    pub offset: usize,
    pub session_id: Option<String>,
    pub hit_offset: usize,
}

#[derive(Debug, Serialize)]
pub struct Hit {
    ordinal: usize,
    role: String,
    timestamp: i64,
    field: &'static str,
    snippet: String,
}

#[derive(Debug, Serialize)]
pub struct Group {
    pub session_id: String,
    pub session_title: String,
    pub project_path: String,
    pub platform_id: String,
    pub hits: Vec<Hit>,
    pub count: usize,
    pub metadata: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stats: Option<SessionMessageStats>,
    updated_at: i64,
}

#[derive(Default, Serialize)]
pub struct Page {
    pub groups: Vec<Group>,
    pub next: Option<usize>,
    pub failed: usize,
}

pub(super) struct Search {
    query: String,
    fold_case: bool,
    generation: u64,
    options: Options,
    since: i64,
    scanned: usize,
    page: Page,
}

fn excerpt(text: &str, q: &str, fold_case: bool) -> Option<String> {
    // Avoid allocating a lowercased copy for the common CJK-only search.
    let i = if fold_case {
        let lower = text.to_lowercase();
        let offset = lower.find(q)?;
        if lower.len() == text.len() && text.is_char_boundary(offset) {
            offset
        } else {
            let mut n = 0;
            text.char_indices()
                .find(|(_, c)| {
                    let found = n >= offset;
                    n += c.to_lowercase().map(char::len_utf8).sum::<usize>();
                    found
                })
                .map_or(0, |(i, _)| i)
        }
    } else {
        text.find(q)?
    };
    let start = text[..i].char_indices().rev().nth(59).map_or(0, |(i, _)| i);
    let end = text[i..]
        .char_indices()
        .nth(q.chars().count().min(512) + 80)
        .map_or(text.len(), |(n, _)| i + n);
    Some(format!(
        "{}{}{}",
        if start > 0 { "…" } else { "" },
        &text[start..end],
        if end < text.len() { "…" } else { "" }
    ))
}

impl Search {
    pub(super) fn new(query: &str, options: Options, generation: u64) -> Self {
        let since = if options.days == 0 {
            0
        } else {
            super::now_millis() - i64::from(options.days) * 86_400_000
        };
        let query = query.trim().to_lowercase();
        Self {
            fold_case: query.chars().any(char::is_lowercase),
            query,
            generation,
            options,
            since,
            scanned: 0,
            page: Page::default(),
        }
    }

    pub(super) fn check(&self) -> Result<(), String> {
        if self.generation != 0 && self.generation != GENERATION.load(Ordering::Relaxed) {
            return Err("search_cancelled".into());
        }
        Ok(())
    }

    pub(super) fn titles_only(&self) -> bool {
        self.options.titles_only
    }

    pub(super) fn selected_id(&self) -> Option<&str> {
        self.options.session_id.as_deref()
    }

    fn contains(&self, text: &str) -> bool {
        if self.fold_case {
            text.to_lowercase().contains(&self.query)
        } else {
            text.contains(&self.query)
        }
    }

    // File-backed adapters can skip previous pages before opening or
    // decompressing their logs. Include unreadable and child files in the cursor.
    pub(super) fn skip_file(&mut self) -> bool {
        if self.scanned < self.options.offset {
            self.scanned += 1;
            true
        } else {
            false
        }
    }

    pub(super) fn skipped_file(&mut self, failed: bool) {
        self.scanned += 1;
        if failed {
            self.failed();
        }
    }

    pub(super) fn failed(&mut self) {
        self.page.failed += 1;
    }

    // Stop at a session boundary. The next page resumes at the first unread candidate.
    pub(super) fn stop(&mut self) -> Result<bool, String> {
        self.check()?;
        if self.options.session_id.is_some() && !self.page.groups.is_empty() {
            return Ok(true);
        }
        if self.page.groups.len() >= GROUPS {
            self.page.next = Some(self.scanned);
            return Ok(true);
        }
        Ok(false)
    }

    pub(super) fn visit(
        &mut self,
        session: &SessionSummary,
        load: impl FnOnce() -> Result<Vec<SessionMessage>, String>,
    ) -> Result<(), String> {
        self.scan(session, |emit| {
            for message in load()? {
                emit(message)?;
            }
            Ok(())
        })
    }

    pub(super) fn scan(
        &mut self,
        session: &SessionSummary,
        load: impl FnOnce(&mut dyn FnMut(SessionMessage) -> Result<(), String>) -> Result<(), String>,
    ) -> Result<(), String> {
        self.scanned += 1;
        let opts = &self.options;
        if self.scanned <= opts.offset
            || super::session_time_millis(session.updated_at) < self.since
            || opts.session_id.as_ref().is_some_and(|id| id != &session.id)
            || !super::matches_path(&session.project_path, &opts.path_filter)
        {
            return Ok(());
        }
        let metadata = opts.role.is_empty()
            && [
                session.title.as_str(),
                &session.project_path,
                &session.id,
                session.model.as_deref().unwrap_or_default(),
            ]
            .iter()
            .any(|s| self.contains(s));
        let mut count = 0;
        let mut hits = Vec::new();
        let mut ordinal = 0;
        let limit = if opts.session_id.is_some() { 50 } else { 2 };
        let mut stats = None;
        if !opts.titles_only {
            let mut tally = SessionMessageStats::default();
            let mut in_assistant = false;
            let result = load(&mut |message| {
                super::fold_role_counts([message.role.as_str()], &mut tally, &mut in_assistant);
                let index = ordinal;
                ordinal += 1;
                if index % 64 == 0 {
                    self.check()?;
                }
                if !opts.role.is_empty() && opts.role != message.role {
                    return Ok(());
                }
                for (field, content) in [
                    ("content", Some(message.content.as_str())),
                    ("thinking", message.thinking.as_deref()),
                    ("system", message.system.as_deref()),
                ] {
                    if field != "content" && !opts.extras {
                        break;
                    }
                    let Some(text) = content else { continue };
                    if hits.len() >= limit || count < opts.hit_offset {
                        if !self.contains(text) {
                            continue;
                        }
                    } else if let Some(snippet) = excerpt(text, &self.query, self.fold_case) {
                        hits.push(Hit {
                            ordinal: index,
                            role: message.role.clone(),
                            timestamp: message.timestamp,
                            field,
                            snippet,
                        });
                    } else {
                        continue;
                    }
                    count += 1;
                    break;
                }
                Ok(())
            });
            self.check()?;
            if result.is_err() {
                self.failed();
            } else {
                tally.total = tally.user.saturating_add(tally.assistant);
                stats = Some(tally);
            }
        }
        if metadata || count > 0 {
            self.page.groups.push(Group {
                session_id: session.id.clone(),
                session_title: session.title.chars().take(300).collect(),
                project_path: super::normalize_project_path(&session.project_path)
                    .unwrap_or_default(),
                platform_id: session.platform_id.clone(),
                updated_at: super::session_time_millis(session.updated_at),
                metadata,
                count,
                hits,
                stats,
            });
        }
        Ok(())
    }

    pub(super) fn finish(mut self) -> Result<Page, String> {
        self.check()?;
        self.page
            .groups
            .sort_by_key(|g| std::cmp::Reverse(g.updated_at));
        Ok(self.page)
    }
}

pub fn run(platform: &str, query: &str, options: Options, generation: u64) -> Result<Page, String> {
    let mut search = Search::new(query, options, generation);
    if search.query.is_empty() {
        return Ok(Page::default());
    }
    search.check()?;
    match platform {
        "codex" => super::codex::search_codex_messages(&mut search)?,
        "claude-code" => super::claude::search_claude_messages(&mut search)?,
        "pi" => super::omp::PI.search(&mut search)?,
        "omp" => super::omp::OMP.search(&mut search)?,
        "dsh" => super::dsh::search_dsh_messages(&mut search)?,
        _ => {
            let mut sessions = super::list_sessions_all(platform)?;
            sessions.sort_by(|a, b| b.updated_at.cmp(&a.updated_at).then(a.id.cmp(&b.id)));
            for summary in sessions {
                if search.stop()? {
                    break;
                }
                search.scan(&summary, |emit| {
                    let mut visit = |message| emit(message).map(|_| false);
                    let id = &summary.id;
                    match platform {
                        "qwen" => super::qwen::visit_messages(id, &mut visit),
                        "kiro" => super::kiro::visit_messages(id, &mut visit),
                        "kimi" => super::kimi::visit_messages(id, &mut visit),
                        "grok" => super::grok::visit_messages(id, &mut visit),
                        "workbuddy" => super::workbuddy::visit_messages(id, &mut visit),
                        "antigravity" => super::antigravity::visit_messages(id, &mut visit),
                        "cursor" => super::cursor::visit_messages(id, &mut visit),
                        _ => {
                            for message in super::get_session_messages(platform, id, 0, usize::MAX)?
                            {
                                emit(message)?;
                            }
                            Ok(())
                        }
                    }
                })?;
            }
        }
    }
    search.finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample(i: usize) -> SessionSummary {
        SessionSummary {
            id: i.to_string(),
            title: "Test".into(),
            project_path: "/repo".into(),
            model: None,
            started_at: 0,
            updated_at: super::super::now_millis(),
            message_count: None,
            tokens_used: None,
            platform_id: "codex".into(),
            source: None,
        }
    }
    #[test]
    fn search_filters_before_reading_and_tracks_raw_offsets() {
        let mut s = Search::new(
            " 中文 ",
            Options {
                path_filter: "/repo".into(),
                role: "assistant".into(),
                extras: true,
                ..Default::default()
            },
            0,
        );
        let mut other = sample(1);
        other.project_path = "/repo2".into();
        s.visit(&other, || panic!("out of scope")).unwrap();
        s.visit(&sample(2), || {
            Ok(vec![
                SessionMessage::new("user", "中文", 1),
                SessionMessage::new("assistant", "x", 1).with_thinking(Some("中文".into())),
                SessionMessage::new("assistant", "中文".repeat(5000), 1),
            ])
        })
        .unwrap();
        let page = s.finish().unwrap();
        let group = &page.groups[0];
        assert_eq!(group.count, 2);
        let stats = group.stats.unwrap();
        assert_eq!((stats.total, stats.user, stats.assistant), (2, 1, 1));
        assert_eq!(group.hits[0].ordinal, 1);
        assert_eq!(group.hits[0].field, "thinking");
        assert_eq!(group.hits[1].ordinal, 2);
        assert!(group.hits[1].snippet.len() < 500);
    }

    #[test]
    fn pages_bound_previews_and_support_drill_down() {
        let mut s = Search::new("match", Options::default(), 0);
        for i in 0..90 {
            if s.stop().unwrap() {
                break;
            }
            s.visit(&sample(i), || {
                Ok(vec![SessionMessage::new("user", "MATCH", 0); 100])
            })
            .unwrap();
        }
        let page = s.finish().unwrap();
        assert_eq!(page.next, Some(40));
        assert_eq!(page.groups[0].hits.len(), 2);
        assert_eq!(page.groups[0].count, 100);
        let mut s = Search::new(
            "match",
            Options {
                session_id: Some("9".into()),
                hit_offset: 2,
                ..Default::default()
            },
            0,
        );
        s.visit(&sample(9), || {
            Ok(vec![SessionMessage::new("user", "match", 0); 100])
        })
        .unwrap();
        assert_eq!(s.finish().unwrap().groups[0].hits[0].ordinal, 2);
    }

    #[test]
    fn file_pages_skip_earlier_candidates_and_failures() {
        let mut s = Search::new(
            "中",
            Options {
                offset: 2,
                ..Default::default()
            },
            0,
        );
        assert!(s.skip_file());
        assert!(s.skip_file());
        assert!(!s.skip_file());
        s.skipped_file(true);
        for i in 0..40 {
            s.visit(&sample(i), || {
                Ok(vec![SessionMessage::new("user", "中", 1)])
            })
            .unwrap();
        }
        assert!(s.stop().unwrap());
        let page = s.finish().unwrap();
        assert_eq!(page.next, Some(43));
        assert_eq!(page.failed, 1);
    }

    #[test]
    fn metadata_and_cancellation_do_not_load_messages() {
        let mut s = Search::new(
            "TEST",
            Options {
                titles_only: true,
                ..Default::default()
            },
            0,
        );
        s.visit(&sample(0), || panic!("unexpected read")).unwrap();
        assert!(s.finish().unwrap().groups[0].metadata);
        let old = cancel();
        cancel();
        assert!(run("codex", "x", Options::default(), old).is_err());
    }
}

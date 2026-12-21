use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use chrono::DateTime;
use serde::{Deserialize, Serialize};

use super::{Menu, models::Choice};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Timing {
    pub choice: Choice,
    pub elapsed_ms: u64,
    pub tools_ms: Option<u64>,
    pub reasoning_ms: Option<u64>,
    pub messages_ms: Option<u64>,
}

fn duration(ms: u64) -> String {
    match ms {
        0 => "0s".into(),
        1..=99 => "<0.1s".into(),
        100..=59949 => format!("{:.1}s", ms as f64 / 1000.0),
        _ => {
            let sec = ms.saturating_add(500) / 1000;
            format!("{}m {:02}s", sec / 60, sec % 60)
        }
    }
}

impl Timing {
    pub fn label(&self) -> String {
        let model = if self.choice.model == "gpt-6.3-astra" { "GPT-6.3 Astra".into() } else { self.choice.title(Menu::Model) };
        let effort = self.choice.title(Menu::Effort);
        let mut label = format!("{model} · {effort} effort · {} total", duration(self.elapsed_ms));
        let mut parts = Vec::new();
        let mut other = self.elapsed_ms;
        for (name, value) in [("Reasoning", self.reasoning_ms), ("Tools", self.tools_ms), ("Messages", self.messages_ms)] {
            if let Some(ms) = value {
                parts.push(format!("{name} {}", duration(ms)));
                other = other.saturating_sub(ms);
            }
        }
        if !parts.is_empty() {
            parts.push(format!("Other {}", duration(other)));
            label.push('\n');
            label.push_str(&parts.join(" · "));
        }
        label
    }
}

// Measure the union of open tool calls, including parallel and nested calls.
#[derive(Default)]
pub struct Clock {
    open: HashSet<String>,
    since: Option<Instant>,
    tools_ms: Option<u64>,
    trace: Option<Timing>,
    pub ended: Option<Instant>,
}

impl Clock {
    pub fn tool(&mut self, id: String, start: bool, at: Instant) {
        if start {
            if self.open.insert(id) && self.open.len() == 1 {
                self.since = Some(at);
            }
        } else if self.open.remove(&id) && self.open.is_empty() {
            self.close(at);
        }
    }

    fn close(&mut self, at: Instant) {
        if let Some(start) = self.since.take() {
            *self.tools_ms.get_or_insert(0) += at.saturating_duration_since(start).as_millis() as u64;
        }
    }

    pub fn recorded(&mut self, timing: Timing) {
        self.trace = Some(timing);
    }

    pub fn finish(mut self, choice: Choice, start: Instant) -> Timing {
        let now = self.ended.unwrap_or_else(Instant::now);
        self.close(now);
        let mut result = self.trace.unwrap_or_else(|| Timing { choice: choice.clone(), tools_ms: self.tools_ms, ..Timing::default() });
        if result.choice.model.is_empty() { result.choice.model = choice.model; }
        if result.choice.effort.is_empty() { result.choice.effort = choice.effort; }
        result.elapsed_ms = now.saturating_duration_since(start).as_millis() as u64;
        result
    }
}

// Codex exec omits reasoning timings from stdout. Only look up the exact
// UUIDv7 session for this launch, allowing for the local calendar date.
pub struct Log {
    root: PathBuf,
    work: PathBuf,
    after: u64,
}

impl Log {
    pub fn new(env: &[(String, String)], work: &Path) -> Option<Self> {
        let var = |key| env.iter().find(|(k, _)| k == key).map(|(_, v)| PathBuf::from(v));
        let home = var("CODEX_HOME").or_else(|| var("HOME").or_else(|| var("USERPROFILE")).map(|p| p.join(".codex")))?;
        Some(Self { root: home.join("sessions"), work: work.to_owned(), after: SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_millis() as u64 })
    }

    pub fn read(&self, id: &str) -> Option<Timing> {
        if id.len() != 36 || !super::agents::session_id_ok(id) || id.as_bytes()[14] != b'7' { return None; }
        let epoch = i64::from_str_radix(&id[..13].replace('-', ""), 16).ok()?;
        let suffix = format!("-{id}.jsonl");
        for offset in [0, -86400000, 86400000] {
            let day = DateTime::from_timestamp_millis(epoch + offset)?.format("%Y/%m/%d").to_string();
            let Ok(entries) = std::fs::read_dir(self.root.join(day)) else { continue };
            for entry in entries.flatten() {
                if entry.file_name().to_string_lossy().ends_with(&suffix) && entry.file_type().ok()?.is_file() {
                    let file = std::fs::File::open(entry.path()).ok()?;
                    if file.metadata().ok()?.len() > 64 * 1024 * 1024 { return None; }
                    return parse(BufReader::new(file), &self.work, self.after);
                }
            }
        }
        None
    }
}

// Deserialize only metadata, never tool arguments, reasoning text or replies.
#[derive(Deserialize)]
struct Record {
    timestamp: String,
    #[serde(rename = "type")]
    kind: String,
    payload: Payload,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Payload {
    #[serde(rename = "type")]
    kind: String,
    cwd: Option<PathBuf>,
    turn_id: Option<String>,
    call_id: Option<String>,
    model: Option<String>,
    effort: Option<String>,
    item: Option<Item>,
    started_at_ms: Option<u64>,
    completed_at_ms: Option<u64>,
    duration_ms: Option<u64>,
}

#[derive(Deserialize)]
struct Item {
    #[serde(rename = "type")]
    kind: String,
}

fn parse(reader: impl BufRead, work: &Path, after: u64) -> Option<Timing> {
    let mut lines = reader.lines();
    let meta: Record = serde_json::from_str(&lines.next()?.ok()?).ok()?;
    if meta.kind != "session_meta" || meta.payload.cwd.as_deref()? != work { return None; }
    let mut current = None;
    let mut result = Timing::default();
    let mut calls = HashMap::new();
    let mut spans = Vec::new();
    for line in lines {
        let line = line.ok()?;
        let Ok(record) = serde_json::from_str::<Record>(&line) else { continue };
        let p = record.payload;
        let stamp = || DateTime::parse_from_rfc3339(&record.timestamp).ok().map(|t| t.timestamp_millis() as u64);
        if p.kind == "task_started" && stamp()? >= after {
            current = Some(p.turn_id?);
            calls.clear();
            spans.clear();
            result = Timing::default();
            continue;
        }
        if current.is_none() || (p.turn_id.is_some() && p.turn_id != current) { continue; }
        if record.kind == "turn_context" {
            result.choice = Choice { model: p.model.unwrap_or_default(), effort: p.effort.unwrap_or_default() };
        }
        match p.kind.as_str() {
            "function_call" | "custom_tool_call" => { calls.insert(p.call_id?, stamp()?); }
            "function_call_output" | "custom_tool_call_output" => {
                if let Some(start) = calls.remove(&p.call_id?) { spans.push((start, stamp()?, 0)); }
            }
            "item_completed" => {
                let kind = match p.item?.kind.as_str() {
                    "McpToolCall" | "CommandExecution" | "WebSearch" => 0,
                    "Reasoning" => 1,
                    "AgentMessage" => 2,
                    _ => continue,
                };
                if let (Some(a), Some(b)) = (p.started_at_ms, p.completed_at_ms) { spans.push((a, b, kind)); }
            }
            "task_complete" if p.turn_id == current => {
                result.elapsed_ms = p.duration_ms?;
                let [tools, reasoning, messages] = totals(&spans);
                if spans.is_empty() || tools + reasoning + messages > result.elapsed_ms + 10 { return None; }
                result.tools_ms = Some(tools);
                result.reasoning_ms = (reasoning > 0).then_some(reasoning);
                result.messages_ms = (messages > 0).then_some(messages);
                return Some(result);
            }
            _ => {}
        }
    }
    None
}

// Assign overlapping intervals once, preferring tools over reasoning and messages.
fn totals(spans: &[(u64, u64, usize)]) -> [u64; 3] {
    let mut edges = Vec::new();
    for &(a, b, kind) in spans {
        if b > a {
            edges.extend([(a, kind, 1), (b, kind, -1)]);
        }
    }
    edges.sort_unstable();
    let mut active = [0; 3];
    let mut sums = [0; 3];
    let mut last = 0;
    for (time, kind, delta) in edges {
        if let Some(k) = active.iter().position(|&n| n > 0) { sums[k] += time - last; }
        active[kind] += delta;
        last = time;
    }
    sums
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn nested_and_parallel_calls_count_once() {
        let mut clock = Clock::default();
        let start = Instant::now();
        for (id, open, ms) in [("a",true,0),("b",true,10),("a",false,20),("b",false,30),("c",true,35),("c",false,40)] {
            clock.tool(id.into(), open, start + Duration::from_millis(ms));
        }
        assert_eq!(clock.tools_ms, Some(35));
        assert_eq!(totals(&[(0,30,0),(5,20,0),(25,40,1),(40,47,2)]), [30,10,7]);
    }

    #[test]
    fn resumed_sessions_only_measure_the_new_turn_in_this_project() {
        let log = r#"{"type":"session_meta","timestamp":"2026-01-01T00:00:00Z","payload":{"cwd":"project"}}
{"type":"event_msg","timestamp":"2026-01-01T00:00:00Z","payload":{"type":"task_started","turn_id":"previous"}}
{"type":"event_msg","timestamp":"2026-01-01T00:00:01Z","payload":{"type":"task_complete","turn_id":"previous","duration_ms":1000}}
{"type":"event_msg","timestamp":"2026-01-01T00:00:02Z","payload":{"type":"task_started","turn_id":"new"}}
{"type":"turn_context","timestamp":"2026-01-01T00:00:02Z","payload":{"turn_id":"new","model":"test-model","effort":"high"}}
{"type":"event_msg","timestamp":"2026-01-01T00:00:03Z","payload":{"type":"item_completed","item":{"type":"Reasoning"},"started_at_ms":1767225602000,"completed_at_ms":1767225603000}}
{"type":"event_msg","timestamp":"2026-01-01T00:00:04Z","payload":{"type":"task_complete","turn_id":"new","duration_ms":2000}}"#;
        let parse_at = |dir: &str, after| parse(log.as_bytes(), Path::new(dir), after);
        assert!(parse_at("elsewhere", 1767225601000).is_none());
        assert!(parse_at("project", 1767225603000).is_none());
        let timing = parse_at("project", 1767225601000).unwrap();
        assert_eq!(timing.label(), "test-model · High effort · 2.0s total\nReasoning 1.0s · Tools 0s · Other 1.0s");
    }

    #[test]
    fn legacy_turns_load_without_making_up_times() {
        let mut turn: crate::shell::agentbar::store::Turn = serde_json::from_str(r#"{"agent":"Codex","prompt":"test","reply":"ok","steps":[],"outcome":"answered"}"#).unwrap();
        assert!(turn.timing.is_none());
        turn.timing = Some(Timing { elapsed_ms: 597257, ..Default::default() });
        let saved = serde_json::to_string(&turn).unwrap();
        assert_eq!(turn, serde_json::from_str(&saved).unwrap());
        assert_eq!(turn.timing.unwrap().label(), "Default · Default effort · 9m 57s total");
    }
}

//! What each agent's live streams hold right now, so a page that connects mid-turn shows the
//! reasoning and code already streamed instead of "Waiting for the next tokens…".
//!
//! Token chunks are ephemeral: never stored, never replayed. The event bus runs every envelope
//! through [`StreamTails::apply`] in emit order, just before it broadcasts it, and the server
//! sends [`StreamTails::agents`] with the snapshot a connection starts from. The tails keep and
//! clear exactly what the client's buffers (`apps/desktop-client/src/data/streams.ts`) do: the
//! reasoning trace of the agent's current task, the files its current turn writes (at most
//! [`MAX_FILES`], a path-less chunk going to the file in progress), the code dropped when its
//! next turn starts, everything forgotten when it is dismissed. Each stream keeps its last
//! [`TAIL_BYTES`], from the start of a line, and counts the complete lines before that, so line
//! numbers match the live view's.

use std::collections::HashMap;

use office_protocol::*;

/// Text kept per stream: the reasoning, or one file's code.
pub const TAIL_BYTES: usize = 8 * 1024;
/// Files kept per agent (`MAX_FILES_PER_AGENT` in the client's `src/data/streams.ts`).
pub const MAX_FILES: usize = 12;
/// Where the client files a code chunk that has no path and no file in progress.
const UNTITLED: &str = "(untitled)";

#[derive(Debug, Clone, Default, PartialEq)]
struct Tail {
    task_id: Option<TaskId>,
    /// Complete lines dropped from the front.
    first_line: u32,
    text: String,
}

impl Tail {
    fn push(&mut self, delta: &str) {
        self.text.push_str(delta);
        if self.text.len() <= TAIL_BYTES {
            return;
        }
        let bytes = self.text.as_bytes();
        let excess = bytes.len() - TAIL_BYTES;
        // Drop at least `excess` bytes, up to the end of a line, so the tail starts one.
        let cut = match bytes[excess - 1..].iter().position(|&b| b == b'\n') {
            Some(i) => excess + i,
            None => {
                // The line still being written is longer than the whole tail: keep its end.
                let mut cut = excess;
                while !self.text.is_char_boundary(cut) {
                    cut += 1;
                }
                cut
            }
        };
        let dropped = bytes[..cut].iter().filter(|&&b| b == b'\n').count();
        self.first_line = self
            .first_line
            .saturating_add(u32::try_from(dropped).unwrap_or(u32::MAX));
        self.text.drain(..cut);
    }

    fn wire(&self, path: Option<&str>) -> StreamTail {
        StreamTail {
            task_id: self.task_id.clone(),
            path: path.map(str::to_owned),
            first_line: self.first_line,
            text: self.text.clone(),
        }
    }
}

#[derive(Debug, Default)]
struct AgentTail {
    /// Project of the agent's latest chunk.
    project_id: Option<ProjectId>,
    thought: Option<Tail>,
    /// One per file, in the order the files were first written.
    code: Vec<(String, Tail)>,
    active_path: Option<String>,
}

impl AgentTail {
    fn is_empty(&self) -> bool {
        self.thought.is_none() && self.code.is_empty()
    }
}

/// The recent token text of every agent, per stream.
#[derive(Debug, Default)]
pub struct StreamTails {
    agents: HashMap<AgentId, AgentTail>,
}

impl StreamTails {
    /// Follows one envelope, as the client's live view would.
    pub fn apply(&mut self, envelope: &Envelope) {
        match &envelope.event {
            ServerEvent::TokenStreamChunk {
                agent_id,
                task_id,
                stream_type,
                delta_text,
                path,
            } => {
                let agent = self.agents.entry(agent_id.clone()).or_default();
                if envelope.project_id.is_some() {
                    agent.project_id = envelope.project_id.clone();
                }
                match stream_type {
                    StreamType::Thought => {
                        let thought = agent.thought.get_or_insert_with(Tail::default);
                        if task_id.is_some()
                            && thought.task_id.is_some()
                            && *task_id != thought.task_id
                        {
                            // Another task starts a fresh reasoning trace.
                            *thought = Tail::default();
                        }
                        if task_id.is_some() {
                            thought.task_id = task_id.clone();
                        }
                        thought.push(delta_text);
                    }
                    StreamType::Code => {
                        // A turn's final flush carries no path: it belongs to the file in progress.
                        let key = path
                            .clone()
                            .or_else(|| agent.active_path.clone())
                            .unwrap_or_else(|| UNTITLED.to_owned());
                        let at = match agent.code.iter().position(|(p, _)| *p == key) {
                            Some(at) => at,
                            None => {
                                agent.code.push((key.clone(), Tail::default()));
                                if agent.code.len() > MAX_FILES {
                                    agent.code.remove(0);
                                }
                                agent.code.len() - 1
                            }
                        };
                        let file = &mut agent.code[at].1;
                        if task_id.is_some() {
                            file.task_id = task_id.clone();
                        }
                        file.push(delta_text);
                        agent.active_path = Some(key);
                    }
                }
            }
            // A new turn starts with a clean code view; the reasoning trace carries on.
            ServerEvent::TurnStarted { turn } => {
                if let Some(agent) = self.agents.get_mut(&turn.agent_id) {
                    agent.code.clear();
                    agent.active_path = None;
                    if agent.is_empty() {
                        self.agents.remove(&turn.agent_id);
                    }
                }
            }
            ServerEvent::AgentUpdated { agent } if agent.dismissed_at.is_some() => {
                self.agents.remove(&agent.id);
            }
            _ => {}
        }
    }

    /// What the agents of `project` have streamed, ordered by agent id.
    pub fn agents(&self, project: Option<&str>) -> Vec<AgentStreams> {
        let Some(project) = project else {
            return Vec::new();
        };
        let mut out: Vec<AgentStreams> = self
            .agents
            .iter()
            .filter(|(_, a)| a.project_id.as_deref() == Some(project) && !a.is_empty())
            .map(|(id, a)| AgentStreams {
                agent_id: id.clone(),
                thought: a.thought.as_ref().map(|t| t.wire(None)),
                code: a.code.iter().map(|(p, t)| t.wire(Some(p))).collect(),
                active_path: a.active_path.clone(),
            })
            .collect();
        out.sort_by(|a, b| a.agent_id.cmp(&b.agent_id));
        out
    }

    /// Agents with something held (tests, diagnostics).
    pub fn len(&self) -> usize {
        self.agents.len()
    }

    pub fn is_empty(&self) -> bool {
        self.agents.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PRJ: &str = "prj_1";
    const KAI: &str = "agt_kai";

    fn chunk(stream: StreamType, text: &str, path: Option<&str>, task: Option<&str>) -> Envelope {
        Envelope::new(
            0,
            Some(PRJ.into()),
            0,
            ServerEvent::TokenStreamChunk {
                agent_id: KAI.into(),
                task_id: task.map(str::to_owned),
                stream_type: stream,
                delta_text: text.into(),
                path: path.map(str::to_owned),
            },
        )
    }

    fn thought(text: &str, task: &str) -> Envelope {
        chunk(StreamType::Thought, text, None, Some(task))
    }

    fn code(text: &str, path: Option<&str>) -> Envelope {
        chunk(StreamType::Code, text, path, Some("tsk_111"))
    }

    fn turn_started(agent: &str) -> Envelope {
        let mut turn = samples::turn();
        turn.agent_id = agent.into();
        Envelope::new(9, Some(PRJ.into()), 0, ServerEvent::TurnStarted { turn })
    }

    fn kai(tails: &StreamTails) -> AgentStreams {
        tails
            .agents(Some(PRJ))
            .into_iter()
            .find(|a| a.agent_id == KAI)
            .expect("Kai has streamed")
    }

    /// Every line of `text` as the client splits it, from absolute line `first`.
    fn numbered(t: &StreamTail) -> Vec<(u32, String)> {
        t.text
            .split('\n')
            .enumerate()
            .map(|(i, l)| (t.first_line + i as u32, l.to_owned()))
            .collect()
    }

    #[test]
    fn joins_chunks_per_stream_and_file_in_the_order_files_were_first_written() {
        let mut tails = StreamTails::default();
        tails.apply(&thought("Read the con", "tsk_111"));
        tails.apply(&thought("tract.\nChecked the enum", "tsk_111"));
        tails.apply(&code("export function Task", Some("src/TaskBoard.tsx")));
        tails.apply(&code("export const slice", Some("src/boardSlice.ts")));
        tails.apply(&code("Board() {\n", Some("src/TaskBoard.tsx")));
        // The final flush of a turn has no path: it belongs to the file in progress.
        tails.apply(&code("  return null;\n}\n", None));
        let a = kai(&tails);
        let t = a.thought.expect("reasoning");
        assert_eq!(
            (t.task_id.as_deref(), t.path, t.first_line, t.text.as_str()),
            (
                Some("tsk_111"),
                None,
                0,
                "Read the contract.\nChecked the enum"
            )
        );
        let files: Vec<(Option<&str>, &str)> = a
            .code
            .iter()
            .map(|c| (c.path.as_deref(), c.text.as_str()))
            .collect();
        assert_eq!(
            files,
            vec![
                (
                    Some("src/TaskBoard.tsx"),
                    "export function TaskBoard() {\n  return null;\n}\n"
                ),
                (Some("src/boardSlice.ts"), "export const slice"),
            ]
        );
        assert_eq!(a.active_path.as_deref(), Some("src/TaskBoard.tsx"));
        // Nothing for other projects, or for none.
        assert!(tails.agents(Some("prj_other")).is_empty());
        assert!(tails.agents(None).is_empty());
    }

    #[test]
    fn keeps_a_bounded_tail_from_the_start_of_a_line_and_counts_the_lines_before_it() {
        let mut tails = StreamTails::default();
        let line = |n: usize| format!("const line{n:05} = {n}; // {}\n", "x".repeat(n % 40));
        let all: Vec<String> = (0..5_000).map(line).collect();
        // In chunks that end mid-line, as the model streams them.
        let text = all.concat();
        for piece in text.as_bytes().chunks(97) {
            tails.apply(&code(std::str::from_utf8(piece).unwrap(), Some("a.ts")));
        }
        tails.apply(&code("const partial", Some("a.ts")));
        let a = kai(&tails);
        let t = &a.code[0];
        assert!(t.text.len() <= TAIL_BYTES, "{} bytes", t.text.len());
        assert!(
            t.text.len() > TAIL_BYTES - 100,
            "cut at the line boundary nearest the budget"
        );
        // Starts on a line; the lines carry their real numbers, up to the partial one.
        let lines = numbered(t);
        let (last_n, last) = lines.last().unwrap();
        assert_eq!((*last_n, last.as_str()), (5_000, "const partial"));
        for (n, l) in &lines[..lines.len() - 1] {
            assert_eq!(format!("{l}\n"), all[*n as usize]);
        }
        assert_eq!(t.first_line as usize + lines.len() - 1, 5_000);
    }

    #[test]
    fn keeps_the_end_of_a_line_longer_than_the_tail_without_splitting_a_character() {
        let mut tails = StreamTails::default();
        tails.apply(&thought("first\nsecond\n", "tsk_111"));
        // Reasoning that never breaks the line, with multi-byte characters.
        for _ in 0..3_000 {
            tails.apply(&thought("é…", "tsk_111"));
        }
        let t = kai(&tails).thought.unwrap();
        assert!(t.text.len() <= TAIL_BYTES);
        assert!(t.text.chars().all(|c| c == 'é' || c == '…'));
        assert!(t.text.ends_with('…'));
        // The two complete lines are gone; the long one is still line 2.
        assert_eq!(t.first_line, 2);
    }

    #[test]
    fn a_new_task_starts_a_fresh_reasoning_trace_and_a_new_turn_a_clean_code_view() {
        let mut tails = StreamTails::default();
        tails.apply(&thought("old task\n", "tsk_108"));
        tails.apply(&thought("still old\n", "tsk_108"));
        tails.apply(&code("old turn\n", Some("a.ts")));
        // A chunk without a task id carries on the current trace.
        tails.apply(&chunk(StreamType::Thought, "more\n", None, None));
        assert_eq!(
            kai(&tails).thought.unwrap().text,
            "old task\nstill old\nmore\n"
        );

        tails.apply(&thought("new task\n", "tsk_111"));
        let t = kai(&tails).thought.unwrap();
        assert_eq!(
            (t.task_id.as_deref(), t.first_line, t.text.as_str()),
            (Some("tsk_111"), 0, "new task\n")
        );

        // The next turn drops the code (even of the same file); the reasoning stays.
        tails.apply(&turn_started(KAI));
        let a = kai(&tails);
        assert!(a.code.is_empty());
        assert_eq!(a.active_path, None);
        assert!(a.thought.is_some());
        tails.apply(&code("new turn\n", Some("a.ts")));
        assert_eq!(kai(&tails).code[0].text, "new turn\n");
        assert_eq!(kai(&tails).code[0].first_line, 0);

        // Another agent's turn leaves Kai alone.
        tails.apply(&turn_started("agt_mia"));
        assert_eq!(kai(&tails).code.len(), 1);
    }

    #[test]
    fn keeps_twelve_files_per_agent_and_forgets_a_dismissed_agent() {
        let mut tails = StreamTails::default();
        for n in 0..=MAX_FILES {
            tails.apply(&code("x\n", Some(&format!("f{n}.ts"))));
        }
        let a = kai(&tails);
        assert_eq!(a.code.len(), MAX_FILES);
        assert_eq!(a.code[0].path.as_deref(), Some("f1.ts"));
        assert_eq!(
            a.active_path.as_deref(),
            Some(format!("f{MAX_FILES}.ts").as_str())
        );

        let mut agent = samples::agent();
        agent.id = KAI.into();
        let update = |agent: Agent| {
            Envelope::new(10, Some(PRJ.into()), 0, ServerEvent::AgentUpdated { agent })
        };
        tails.apply(&update(agent.clone()));
        assert_eq!(tails.len(), 1, "an edit is not a dismissal");
        agent.dismissed_at = Some(1);
        tails.apply(&update(agent));
        assert!(tails.is_empty());
        assert!(tails.agents(Some(PRJ)).is_empty());
    }
}

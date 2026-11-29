//! Bounded, immediate trigger recognition with no timers or clipboard.

use anyhow::{bail, Result};
use std::collections::BTreeMap;

const MAX_MAPPINGS: usize = 4096;
const MAX_TRIGGER_CHARS: usize = 128;
const MAX_REPLACEMENT_UTF16: usize = 8192;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Expansion {
    pub backspaces: usize,
    pub replacement: String,
}

#[derive(Debug)]
struct Pending {
    input: Vec<char>,
    trigger_len: usize,
    emitted: String,
}

#[derive(Debug)]
pub struct Engine {
    triggers: BTreeMap<Vec<char>, String>,
    history: Vec<char>,
    max_trigger: usize,
    pending: Option<Pending>,
}

impl Engine {
    pub fn new(mappings: BTreeMap<String, String>) -> Result<Self> {
        if mappings.len() > MAX_MAPPINGS {
            bail!("keymap contains more than {MAX_MAPPINGS} mappings");
        }
        let mut triggers = BTreeMap::new();
        for (trigger, replacement) in mappings {
            let chars: Vec<char> = trigger.chars().collect();
            if chars.is_empty() || chars.len() > MAX_TRIGGER_CHARS {
                bail!(
                    "keymap trigger must contain 1..={MAX_TRIGGER_CHARS} characters: {trigger:?}"
                );
            }
            if chars.iter().any(|c| c.is_control()) {
                bail!("keymap trigger cannot contain control characters: {trigger:?}");
            }
            if replacement.encode_utf16().count() > MAX_REPLACEMENT_UTF16 {
                bail!("keymap replacement is too long for trigger {trigger:?}");
            }
            triggers.insert(chars, replacement);
        }
        let keys: Vec<&Vec<char>> = triggers.keys().collect();
        for (index, left) in keys.iter().enumerate() {
            for right in keys.iter().skip(index + 1) {
                if is_suffix(left, right) || is_suffix(right, left) {
                    bail!(
                        "ambiguous immediate keymap triggers {:?} and {:?}",
                        left.iter().collect::<String>(),
                        right.iter().collect::<String>()
                    );
                }
            }
        }
        let max_trigger = triggers.keys().map(Vec::len).max().unwrap_or(1);
        Ok(Self {
            triggers,
            history: Vec::with_capacity(max_trigger),
            max_trigger,
            pending: None,
        })
    }

    pub fn push(&mut self, ch: char) -> Option<Expansion> {
        if let Some(pending) = self.pending.take() {
            let mut input = pending.input;
            input.push(ch);
            if self
                .triggers
                .keys()
                .any(|trigger| trigger.starts_with(&input))
            {
                let exact = self.triggers.get(&input).cloned();
                let backspaces =
                    pending.emitted.encode_utf16().count() + input.len() - pending.trigger_len - 1;
                let trigger_len = pending.trigger_len;
                let emitted = pending.emitted;
                if let Some(replacement) = exact {
                    let has_longer = self
                        .triggers
                        .keys()
                        .any(|trigger| is_prefix(&input, trigger));
                    if has_longer {
                        self.pending = Some(Pending {
                            trigger_len: input.len(),
                            input,
                            emitted: replacement.clone(),
                        });
                    }
                    self.history.clear();
                    return Some(Expansion {
                        backspaces,
                        replacement,
                    });
                }
                self.pending = Some(Pending {
                    input,
                    trigger_len,
                    emitted,
                });
                return None;
            }
            self.history.clear();
        }

        self.history.push(ch);
        if self.history.len() > self.max_trigger {
            self.history.remove(0);
        }
        let (trigger, replacement) = self
            .triggers
            .iter()
            .filter(|(trigger, _)| is_suffix(trigger, &self.history))
            .max_by_key(|(trigger, _)| trigger.len())?;
        let expansion = Expansion {
            backspaces: trigger.len() - 1,
            replacement: replacement.clone(),
        };
        if self
            .triggers
            .keys()
            .any(|candidate| is_prefix(trigger, candidate))
        {
            self.pending = Some(Pending {
                input: trigger.clone(),
                trigger_len: trigger.len(),
                emitted: replacement.clone(),
            });
        }
        self.history.clear();
        Some(expansion)
    }

    pub fn backspace(&mut self) {
        self.pending = None;
        self.history.pop();
    }

    pub fn reset(&mut self) {
        self.pending = None;
        self.history.clear();
    }
}

fn is_prefix(left: &[char], right: &[char]) -> bool {
    left.len() < right.len() && right.starts_with(left)
}

fn is_suffix(left: &[char], right: &[char]) -> bool {
    left.len() <= right.len() && right.ends_with(left)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn engine(entries: &[(&str, &str)]) -> Engine {
        Engine::new(
            entries
                .iter()
                .map(|(trigger, replacement)| (trigger.to_string(), replacement.to_string()))
                .collect(),
        )
        .unwrap()
    }

    fn type_text(engine: &mut Engine, text: &str) -> Option<Expansion> {
        text.chars().find_map(|ch| engine.push(ch))
    }

    #[test]
    fn replaces_exact_case_sensitive_trigger_without_an_end_character() {
        let mut engine = engine(&[("#alpha", "α"), ("#Alpha", "Α")]);
        assert_eq!(
            type_text(&mut engine, "#alpha"),
            Some(Expansion {
                backspaces: 5,
                replacement: "α".into()
            })
        );
        assert_eq!(engine.push('.'), None);
        assert_eq!(
            type_text(&mut engine, "#Alpha"),
            Some(Expansion {
                backspaces: 5,
                replacement: "Α".into()
            })
        );
    }

    #[test]
    fn arbitrary_prefix_and_empty_replacement_work() {
        let mut engine = engine(&[(">>star", "★"), ("#->", "→"), (";em", "")]);
        assert_eq!(type_text(&mut engine, ">>star").unwrap().replacement, "★");
        assert_eq!(type_text(&mut engine, "#->").unwrap().backspaces, 2);
        assert_eq!(type_text(&mut engine, ";em").unwrap().replacement, "");
    }

    #[test]
    fn replacement_does_not_reenter_the_recognizer() {
        let mut engine = engine(&[("#a", "#b"), ("#b", "done")]);
        assert_eq!(type_text(&mut engine, "#a").unwrap().replacement, "#b");
        assert_eq!(type_text(&mut engine, "x#b").unwrap().replacement, "done");
    }

    #[test]
    fn backspace_restores_a_prefix_before_the_next_character() {
        let mut engine = engine(&[("#ab", "ok")]);
        type_text(&mut engine, "#ax");
        engine.backspace();
        assert_eq!(type_text(&mut engine, "b").unwrap().replacement, "ok");
    }

    #[test]
    fn reset_and_bounded_history_leave_no_stuck_state() {
        let mut engine = engine(&[("#ab", "ok")]);
        engine.push('#');
        engine.reset();
        assert_eq!(type_text(&mut engine, "ab"), None);
        for _ in 0..1000 {
            engine.push('x');
        }
        assert!(engine.history.len() <= 3);
    }

    #[test]
    fn overlapping_prefix_replaces_immediately_then_rewrites_the_longer_entry() {
        let mut engine = engine(&[("#delta", "δ"), ("#deltavar", "δvar")]);
        assert_eq!(
            type_text(&mut engine, "#delta"),
            Some(Expansion {
                backspaces: 5,
                replacement: "δ".into()
            })
        );
        assert_eq!(engine.push('v'), None);
        assert_eq!(engine.push('a'), None);
        assert_eq!(
            engine.push('r'),
            Some(Expansion {
                backspaces: 3,
                replacement: "δvar".into()
            })
        );
        assert_eq!(engine.push('.'), None);
    }

    #[test]
    fn rewrite_counts_utf16_replacement_and_only_previous_continuation_chars() {
        let mut engine = engine(&[("#a", "😀"), ("#abc", "done")]);
        assert_eq!(type_text(&mut engine, "#a").unwrap().replacement, "😀");
        assert_eq!(engine.push('b'), None);
        assert_eq!(
            engine.push('c'),
            Some(Expansion {
                backspaces: 3,
                replacement: "done".into()
            })
        );
    }

    #[test]
    fn a_chain_of_prefixes_can_rewrite_more_than_once() {
        let mut engine = engine(&[("#a", "A"), ("#ab", "B"), ("#abc", "C")]);
        assert_eq!(type_text(&mut engine, "#a").unwrap().replacement, "A");
        assert_eq!(engine.push('b').unwrap().replacement, "B");
        assert_eq!(
            engine.push('c'),
            Some(Expansion {
                backspaces: 1,
                replacement: "C".into()
            })
        );
    }

    #[test]
    fn divergence_or_cancellation_prevents_a_later_rewrite() {
        for cancel in [Engine::reset, Engine::backspace] {
            let mut engine = engine(&[("#delta", "δ"), ("#deltavar", "δvar")]);
            type_text(&mut engine, "#delta");
            cancel(&mut engine);
            assert_eq!(type_text(&mut engine, "var"), None);
        }

        let mut engine = engine(&[("#delta", "δ"), ("#deltavar", "δvar")]);
        type_text(&mut engine, "#delta");
        assert_eq!(engine.push('v'), None);
        assert_eq!(engine.push('x'), None);
        assert_eq!(type_text(&mut engine, "ar"), None);
    }

    #[test]
    fn rejects_suffix_and_invalid_triggers_but_allows_prefixes() {
        assert!(engine_result(&[("#a", "a"), ("#ab", "b")]).is_ok());
        assert!(engine_result(&[("ab", "a"), ("cab", "b")]).is_err());
        assert!(engine_result(&[("", "empty")]).is_err());
        assert!(engine_result(&[("a\nb", "newline")]).is_err());
    }

    fn engine_result(entries: &[(&str, &str)]) -> Result<Engine> {
        Engine::new(
            entries
                .iter()
                .map(|(trigger, replacement)| (trigger.to_string(), replacement.to_string()))
                .collect(),
        )
    }
}

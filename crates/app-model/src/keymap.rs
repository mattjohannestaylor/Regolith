//! Chords, keymaps and the hotkey file (REQ-CMD-5).

use std::collections::BTreeMap;

use crate::contract::{Chord, CommandSpec, Conflict, Keymap, KeymapError};
use crate::tomlite::{self, Line};

const NAMED_KEYS: [&str; 16] = [
    "Enter",
    "Tab",
    "Space",
    "Escape",
    "Backspace",
    "Delete",
    "Insert",
    "Home",
    "End",
    "PageUp",
    "PageDown",
    "Up",
    "Down",
    "Left",
    "Right",
    "Menu",
];

fn bad(text: &str) -> KeymapError {
    KeymapError::BadChord(text.to_string())
}

fn canonical_key(token: &str) -> Option<String> {
    let mut chars = token.chars();
    let first = chars.next()?;
    if chars.next().is_none() {
        return if first.is_alphanumeric() {
            Some(first.to_uppercase().collect())
        } else if ",.;/'[]\\-=`".contains(first) {
            Some(first.to_string())
        } else {
            None
        };
    }
    if let Some(n) = token.strip_prefix(['F', 'f'])
        && let Ok(n) = n.parse::<u8>()
        && (1..=24).contains(&n)
    {
        return Some(format!("F{n}"));
    }
    NAMED_KEYS
        .iter()
        .find(|k| k.eq_ignore_ascii_case(token))
        .map(|k| (*k).to_string())
}

pub(crate) fn parse_chord(text: &str) -> Result<Chord, KeymapError> {
    let tokens: Vec<&str> = text.split('+').collect();
    let (key, mods) = tokens.split_last().ok_or_else(|| bad(text))?;
    let mut chord = Chord {
        ctrl: false,
        alt: false,
        shift: false,
        logo: false,
        key: canonical_key(key.trim()).ok_or_else(|| bad(text))?,
    };
    for m in mods {
        let flag = match m.trim().to_lowercase().as_str() {
            "ctrl" | "control" | "mod" => &mut chord.ctrl,
            "alt" | "option" => &mut chord.alt,
            "shift" => &mut chord.shift,
            "super" | "logo" | "meta" | "cmd" | "win" => &mut chord.logo,
            _ => return Err(bad(text)),
        };
        if *flag {
            return Err(bad(text));
        }
        *flag = true;
    }
    Ok(chord)
}

pub(crate) fn chord_to_text(c: &Chord) -> String {
    let mut parts: Vec<&str> = Vec::new();
    if c.ctrl {
        parts.push("Ctrl");
    }
    if c.alt {
        parts.push("Alt");
    }
    if c.shift {
        parts.push("Shift");
    }
    if c.logo {
        parts.push("Super");
    }
    parts.push(&c.key);
    parts.join("+")
}

struct KeymapImpl {
    /// id to (label, default)
    commands: BTreeMap<String, (String, Option<Chord>)>,
    overrides: BTreeMap<String, Option<Chord>>,
}

pub(crate) fn create(
    commands: &[CommandSpec],
    overrides: &[(String, Option<Chord>)],
) -> Box<dyn Keymap> {
    let mut km = KeymapImpl {
        commands: commands
            .iter()
            .map(|c| {
                (
                    c.id.clone(),
                    (
                        c.label.clone(),
                        c.default_binding
                            .as_deref()
                            .and_then(|b| parse_chord(b).ok()),
                    ),
                )
            })
            .collect(),
        overrides: BTreeMap::new(),
    };
    // Overrides for unknown commands are kept (contract): they have no effect while the command
    // does not exist, and writing them back preserves a hotkeys file from another version.
    for (id, chord) in overrides {
        km.overrides.insert(id.clone(), chord.clone());
    }
    Box::new(km)
}

impl KeymapImpl {
    fn bound_to(&self, chord: &Chord) -> Vec<String> {
        self.commands
            .keys()
            .filter(|id| self.binding(id).as_ref() == Some(chord))
            .cloned()
            .collect()
    }
}

impl Keymap for KeymapImpl {
    fn binding(&self, command: &str) -> Option<Chord> {
        match self.overrides.get(command) {
            Some(o) => o.clone(),
            None => self.commands.get(command).and_then(|(_, d)| d.clone()),
        }
    }

    fn resolve(&self, chord: &Chord) -> Option<String> {
        let mut bound = self.bound_to(chord);
        if bound.len() == 1 { bound.pop() } else { None }
    }

    fn set_binding(
        &mut self,
        command: &str,
        chord: Option<Chord>,
    ) -> Result<Vec<Conflict>, KeymapError> {
        let default = self
            .commands
            .get(command)
            .ok_or_else(|| KeymapError::UnknownCommand(command.to_string()))?
            .1
            .clone();
        if chord == default {
            self.overrides.remove(command);
        } else {
            self.overrides.insert(command.to_string(), chord.clone());
        }
        Ok(match chord {
            Some(c) => {
                let commands = self.bound_to(&c);
                if commands.len() > 1 {
                    vec![Conflict { chord: c, commands }]
                } else {
                    Vec::new()
                }
            }
            None => Vec::new(),
        })
    }

    fn reset(&mut self, command: &str) -> Result<(), KeymapError> {
        if !self.commands.contains_key(command) {
            return Err(KeymapError::UnknownCommand(command.to_string()));
        }
        self.overrides.remove(command);
        Ok(())
    }

    fn conflicts(&self) -> Vec<Conflict> {
        let mut by_chord: BTreeMap<Chord, Vec<String>> = BTreeMap::new();
        for id in self.commands.keys() {
            if let Some(c) = self.binding(id) {
                by_chord.entry(c).or_default().push(id.clone());
            }
        }
        by_chord
            .into_iter()
            .filter(|(_, v)| v.len() > 1)
            .map(|(chord, commands)| Conflict { chord, commands })
            .collect()
    }

    fn overrides(&self) -> Vec<(String, Option<Chord>)> {
        self.overrides
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect()
    }

    fn cheat_sheet(&self) -> String {
        let mut rows: Vec<(String, String)> = self
            .commands
            .iter()
            .filter_map(|(id, (label, _))| {
                self.binding(id).map(|c| (label.clone(), chord_to_text(&c)))
            })
            .collect();
        rows.sort();
        let mut out = String::from("| Command | Shortcut |\n|---|---|\n");
        for (label, chord) in rows {
            out.push_str(&format!("| {label} | {chord} |\n"));
        }
        out
    }
}

pub(crate) fn to_toml(overrides: &[(String, Option<Chord>)]) -> String {
    let mut out = String::from("[bindings]\n");
    for (id, chord) in overrides {
        let text = chord.as_ref().map(chord_to_text).unwrap_or_default();
        out.push_str(&format!(
            "{} = {}\n",
            tomlite::quote(id),
            tomlite::quote(&text)
        ));
    }
    out
}

pub(crate) fn from_toml(text: &str) -> Result<Vec<(String, Option<Chord>)>, KeymapError> {
    let lines = tomlite::parse(text).map_err(KeymapError::BadFile)?;
    let mut in_bindings = false;
    let mut out = Vec::new();
    for line in lines {
        match line {
            Line::Raw(_) => {}
            Line::Table(name) => {
                if name != "bindings" {
                    return Err(KeymapError::BadFile(format!("unknown table [{name}]")));
                }
                in_bindings = true;
            }
            Line::Entry { key, value, .. } => {
                if !in_bindings {
                    return Err(KeymapError::BadFile(format!("{key} is outside [bindings]")));
                }
                let crate::contract::Value::Str(s) = value else {
                    return Err(KeymapError::BadFile(format!("{key} needs a string")));
                };
                let chord = if s.is_empty() {
                    None
                } else {
                    Some(parse_chord(&s)?)
                };
                out.push((key, chord));
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chords_normalize() {
        assert_eq!(
            chord_to_text(&parse_chord("shift+ctrl+alt+super+f5").expect("ok")),
            "Ctrl+Alt+Shift+Super+F5"
        );
        assert_eq!(
            chord_to_text(&parse_chord("mod+enter").expect("ok")),
            "Ctrl+Enter"
        );
        assert_eq!(chord_to_text(&parse_chord("Ctrl+,").expect("ok")), "Ctrl+,");
        for bad in ["", "Ctrl+", "Ctrl+A+B", "Ctrl+Foo", "+", "Ctrl+Ctrl"] {
            assert!(parse_chord(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn an_override_for_an_unknown_command_is_kept_but_never_resolves() {
        let chord = parse_chord("Ctrl+K").expect("ok");
        let km = create(&[], &[("future.command".to_string(), Some(chord.clone()))]);
        assert_eq!(km.resolve(&chord), None);
        assert_eq!(
            km.overrides(),
            vec![("future.command".to_string(), Some(chord))]
        );
    }
}

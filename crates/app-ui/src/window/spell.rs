//! Spelling in the window (E23): after a pause a note is checked off the window's thread, unknown words are
//! underlined, and a right click on one offers replacements and "Add to dictionary". Which words are checked and
//! which dictionary is used is in `crate::spelling`.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use gpui::{EntityId, Task};
use regolith_markdown_editor_engine::Diagnostic;

use super::*;
use crate::spelling::{self, Speller};

/// How long the keyboard rests before a note is checked.
const PAUSE: Duration = Duration::from_millis(400);

/// The loaded dictionaries. All windows share them, so a word added in one is known in the others.
static LOADED: Mutex<BTreeMap<String, Arc<Speller>>> = Mutex::new(BTreeMap::new());

/// The spelling state of one window.
#[derive(Default)]
pub(super) struct Spelling {
    /// `auto`, `off` or a language; the setting as saved.
    pub(super) setting: String,
    /// What the editors ask for replacements; shared with their right-click menu.
    speller: Rc<RefCell<Option<Arc<Speller>>>>,
    /// The check that waits or runs, one for each editor. A newer one takes its place and ends it.
    checks: HashMap<EntityId, Task<()>>,
    /// The unknown word the caret stands in, not underlined while it is being typed.
    held: Option<(EntityId, std::ops::Range<usize>)>,
    loading: Option<Task<()>>,
    /// The dictionaries Settings lists, looked up when it opens.
    pub(super) found: Option<Vec<spelling::Found>>,
}

impl RootView {
    /// Use the dictionary of the saved setting: load it off the window's thread, then check the open notes.
    pub(super) fn start_spelling(&mut self, cx: &mut Context<Self>) {
        let setting = crate::themepref::spelling();
        self.spelling.setting = setting.clone();
        self.spelling.loading = Some(cx.spawn(async move |this, cx| {
            let loaded = cx
                .background_executor()
                .spawn(async move { load(&setting) })
                .await;
            let _ = this.update(cx, |this, cx| {
                match &loaded {
                    Ok(Some(speller)) => this
                        .log
                        .event("spelling", &format!("dictionary {}", speller.language)),
                    Ok(None) => this.log.event("spelling", "no dictionary in use"),
                    Err(reason) => {
                        this.log
                            .event("spelling", &format!("dictionary not read: {reason}"));
                        this.status = this.msgf("spelling.not_read", &[("reason", reason)]);
                    }
                }
                *this.spelling.speller.borrow_mut() = loaded.ok().flatten();
                this.check_all_spelling(cx);
                cx.notify();
            });
        }));
    }

    /// Give a new editor its replacements for the right-click menu.
    pub(super) fn install_spelling(&self, editor: &Entity<EditorState>, cx: &mut Context<Self>) {
        let speller = self.spelling.speller.clone();
        editor.update(cx, |ed, _| {
            ed.on_suggest(move |word| {
                let speller = speller.borrow().clone();
                speller.map(|s| s.suggest(word)).unwrap_or_default()
            });
        });
    }

    fn check_all_spelling(&mut self, cx: &mut Context<Self>) {
        let editors: Vec<_> = self.all_tabs().map(|t| t.editor.clone()).collect();
        for editor in editors {
            self.check_spelling(&editor, cx);
        }
    }

    /// Check `editor` once the keyboard has rested.
    pub(super) fn check_spelling(&mut self, editor: &Entity<EditorState>, cx: &mut Context<Self>) {
        let id = editor.entity_id();
        let is_note = self
            .all_tabs()
            .find(|t| t.editor == *editor)
            .is_some_and(|t| matches!(t.view, TabView::Note | TabView::Loose));
        let speller = self.spelling.speller.borrow().clone().filter(|_| is_note);
        let Some(speller) = speller else {
            self.spelling.checks.remove(&id);
            if !editor.read(cx).diagnostics().is_empty() {
                editor.update(cx, |ed, cx| ed.set_diagnostics(Vec::new(), cx));
            }
            return;
        };
        let weak = editor.downgrade();
        let task = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(PAUSE).await;
            let Ok(text) = weak.read_with(cx, |ed, _| ed.text().to_string()) else {
                return;
            };
            let began = std::time::Instant::now();
            let (text, words) = cx
                .background_executor()
                .spawn(async move {
                    let words = speller.misspelled(&text);
                    (text, words)
                })
                .await;
            let took = began.elapsed().as_millis();
            let _ = this.update(cx, |this, cx| {
                let Some(editor) = weak.upgrade() else {
                    return;
                };
                // An edit since then has its own check waiting.
                if editor.read(cx).text() == text {
                    this.show_spelling(&editor, words, took, cx);
                }
            });
        });
        self.spelling.checks.insert(id, task);
    }

    fn show_spelling(
        &mut self,
        editor: &Entity<EditorState>,
        mut words: Vec<std::ops::Range<usize>>,
        took: u128,
        cx: &mut Context<Self>,
    ) {
        let id = editor.entity_id();
        let (anchor, caret) = editor.read(cx).selection();
        let typing = |word: &std::ops::Range<usize>| anchor == caret && word.end == caret;
        self.spelling.held = words.iter().find(|w| typing(w)).map(|w| (id, w.clone()));
        words.retain(|w| !typing(w));
        let same = {
            let shown = editor.read(cx).diagnostics();
            shown.len() == words.len() && shown.iter().zip(&words).all(|(d, w)| d.range == *w)
        };
        if same {
            return;
        }
        self.log.event(
            "spelling",
            &format!("{} unknown words, checked in {took} ms", words.len()),
        );
        let marks = words
            .into_iter()
            .map(|range| Diagnostic { range })
            .collect();
        editor.update(cx, |ed, cx| ed.set_diagnostics(marks, cx));
    }

    /// The caret moved: a word that was left out because it was being typed is checked now.
    pub(super) fn spelling_caret_moved(
        &mut self,
        editor: &Entity<EditorState>,
        cx: &mut Context<Self>,
    ) {
        let caret = editor.read(cx).selection().1;
        if self
            .spelling
            .held
            .as_ref()
            .is_some_and(|(id, word)| *id == editor.entity_id() && word.end != caret)
        {
            self.spelling.held = None;
            self.check_spelling(editor, cx);
        }
    }

    /// "Add to dictionary": the word goes into the user's word file and is accepted everywhere from now on.
    pub(super) fn learn_word(&mut self, word: &str, cx: &mut Context<Self>) {
        match add_word(word) {
            Ok(()) => {
                self.log.event("spelling", "added a word to the dictionary");
                self.status = self.msgf("spelling.added", &[("word", word)]);
                for speller in LOADED
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .values()
                {
                    speller.learn(word);
                }
                self.check_all_spelling(cx);
            }
            Err(reason) => {
                self.log
                    .event("spelling", &format!("word not added: {reason}"));
                self.status = self.msgf("spelling.not_added", &[("reason", &reason)]);
            }
        }
        cx.notify();
    }

    /// Save the setting and use it in every window.
    pub(super) fn set_spelling(&mut self, setting: &str, cx: &mut Context<Self>) {
        if let Err(reason) = crate::themepref::set_spelling(setting) {
            self.status = self.msgf("spelling.not_saved", &[("reason", &reason)]);
            cx.notify();
            return;
        }
        self.log.event("settings", &format!("spelling {setting}"));
        self.start_spelling(cx);
        let own = self.window_id;
        let others: Vec<_> = self
            .windows
            .borrow()
            .iter()
            .filter(|(id, _)| Some(**id) != own)
            .map(|(_, handle)| *handle)
            .collect();
        for handle in others {
            let _ = handle.update(cx, |view, _window, cx| view.start_spelling(cx));
        }
        cx.notify();
    }
}

/// The dictionary for `setting`, from memory when a window has loaded it before.
fn load(setting: &str) -> Result<Option<Arc<Speller>>, String> {
    let found = spelling::available(&spelling::folders());
    let Some(found) = spelling::choose(setting, &spelling::system_locale(), &found) else {
        return Ok(None);
    };
    let known = |language: &str| {
        LOADED
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(language)
            .cloned()
    };
    if let Some(speller) = known(&found.language) {
        return Ok(Some(speller));
    }
    let own = spelling::words_file()
        .and_then(|path| std::fs::read_to_string(path).ok())
        .unwrap_or_default();
    let speller = Arc::new(Speller::load(found, &own)?);
    LOADED
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .insert(found.language.clone(), speller.clone());
    Ok(Some(speller))
}

/// Write `word` to the end of the user's word file. A file that cannot be read as text is left alone.
fn add_word(word: &str) -> Result<(), String> {
    let path = spelling::words_file().ok_or("there is no settings folder")?;
    let existing = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e.to_string()),
    };
    crate::themepref::write_atomic(&path, &spelling::with_word(&existing, word))
}

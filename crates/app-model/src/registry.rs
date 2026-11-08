//! The command registry (REQ-CMD-1).

use std::collections::BTreeMap;

use crate::contract::{
    CommandSpec, Context, DispatchError, Handler, Keymap, PaletteItem, Registry, RegistryError,
    Surface,
};
use crate::keymap::chord_to_text;

struct Entry {
    spec: CommandSpec,
    handler: Handler,
}

struct RegistryImpl {
    commands: BTreeMap<String, Entry>,
}

pub(crate) fn create() -> Box<dyn Registry> {
    Box::new(RegistryImpl {
        commands: BTreeMap::new(),
    })
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '-' | '_'))
}

impl Registry for RegistryImpl {
    fn register(&mut self, spec: CommandSpec, handler: Handler) -> Result<(), RegistryError> {
        if !valid_id(&spec.id) {
            return Err(RegistryError::BadId(spec.id));
        }
        if self.commands.contains_key(&spec.id) {
            return Err(RegistryError::Duplicate(spec.id));
        }
        self.commands
            .insert(spec.id.clone(), Entry { spec, handler });
        Ok(())
    }

    fn get(&self, id: &str) -> Option<&CommandSpec> {
        self.commands.get(id).map(|e| &e.spec)
    }

    fn commands(&self) -> Vec<&CommandSpec> {
        self.commands.values().map(|e| &e.spec).collect()
    }

    fn is_enabled(&self, id: &str, ctx: &Context) -> bool {
        self.commands
            .get(id)
            .is_some_and(|e| e.spec.enabled_when.eval(ctx))
    }

    fn dispatch(&mut self, id: &str, ctx: &Context, surface: Surface) -> Result<(), DispatchError> {
        let entry = self
            .commands
            .get_mut(id)
            .ok_or_else(|| DispatchError::Unknown(id.to_string()))?;
        if !entry.spec.enabled_when.eval(ctx) {
            return Err(DispatchError::Disabled(id.to_string()));
        }
        (entry.handler)(surface);
        Ok(())
    }

    fn palette(&self, query: &str, ctx: &Context, keymap: &dyn Keymap) -> Vec<PaletteItem> {
        let q = query.trim().to_lowercase();
        let mut items: Vec<PaletteItem> = self
            .commands
            .values()
            .filter(|e| e.spec.enabled_when.eval(ctx))
            .filter(|e| q.is_empty() || e.spec.label.to_lowercase().contains(&q))
            .map(|e| PaletteItem {
                id: e.spec.id.clone(),
                label: e.spec.label.clone(),
                shortcut: keymap.binding(&e.spec.id).map(|c| chord_to_text(&c)),
            })
            .collect();
        items.sort_by(|a, b| a.label.cmp(&b.label).then_with(|| a.id.cmp(&b.id)));
        items
    }
}

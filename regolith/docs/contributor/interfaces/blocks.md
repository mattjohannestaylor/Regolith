# blocks (new crate, section 6.18)

A sketch, not code that compiles. The next session turns it into `contract.rs` and `src/` one work package at a
time (6.18.12). Where this file and the specification differ, the specification wins.

## md-syntax additions (WP 1)
- `pub const BLOCK_KINDS: [&str; 5] = ["mermaid", "rg-svg", "rg-html", "rg-chart", "rg-query"];`
- `pub fn block_kind(info: &str) -> Option<&'static str>`: the first word of a fence's info string, if registered.
- `pub fn parse_yaml(text: &str) -> Result<Yaml, YamlError>` with `Yaml::{Null, Bool, Int, Float, Str, List, Map}`
  (maps keep key order) and `YamlError { line, column, message }`. Limits: depth 8, 16 KB; no anchors, aliases, tags,
  merge keys, tabs or duplicate keys.

## blocks (WP 2 to 6)
- `chart`: `ChartSpec::from_yaml(&Yaml) -> Result<ChartSpec, BlockError>`; `render_chart(&ChartSpec, &Theme, width) -> Svg`.
- `sanitize`: `sanitize_svg(&str) -> Sanitized`; `sanitize_html(&str) -> Sanitized`, with `Sanitized { output: String,
  removed: Vec<Removed> }`. The output only contains the allowlist of 6.18.4 and 6.18.5.
- `query`: `Query::parse(&str) -> Result<Query, QueryError>` (`QueryError { line, column, message, suggestion }`);
  `evaluate(&Query, &dyn QuerySource, &Clock, &Budget, &CancelToken) -> QueryResult`.
- `trait QuerySource`: `rows(&self, from: Source) -> Box<dyn Iterator<Item = Row> + '_>`, `saved_view(&self, name) -> Option<TaskView>`,
  `version(&self) -> u64`. Adapters over `index` and `tasks` live in this crate.
- `QueryResult { rows: Vec<Row>, groups: Vec<Group>, shown: usize, total: usize, partial: bool, view: View, alt: String }`.

## Editor hook (WP 8)
`set_block_provider(kind: &str, f: impl Fn(&BlockSource, Pixels, &Theme) -> Option<(AnyView, Pixels)>)` on the engine
adapter. `BlockSource { kind, text, range }`. `None` leaves the fence as code.

## Tests
`crates/blocks/tests/acceptance_pending.rs` holds one failing stub per requirement. Fixtures to add: `fixtures/queries/`,
`fixtures/blocks/hostile/`, `test-vault/blocks/`.

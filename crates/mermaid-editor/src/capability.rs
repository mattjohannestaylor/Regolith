//! Per-kind editing capabilities (guimermaid ticket, P0).
//!
//! A capability describes what the native editor can honestly do for a Mermaid diagram kind: which
//! items and relations can be added, which fields can be edited, whether direction or title is
//! editable, and which syntax features the renderer does not draw (shown as source-only notices).

use mermaid_rs_renderer::DiagramKind;

/// Broad family used by the UI to choose the right form/list layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiagramFamily {
    Flowchart,
    GraphRelation,
    Sequence,
    Chart,
    Data,
    Board,
    Schema,
}

impl DiagramFamily {
    pub fn key(self) -> &'static str {
        match self {
            DiagramFamily::Flowchart => "flowchart",
            DiagramFamily::GraphRelation => "graph-relation",
            DiagramFamily::Sequence => "sequence",
            DiagramFamily::Chart => "chart",
            DiagramFamily::Data => "data",
            DiagramFamily::Board => "board",
            DiagramFamily::Schema => "schema",
        }
    }
}

/// The item a generic "Add" control creates for a kind.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AddAction {
    /// Stable noun key used by tests and catalog lookups, e.g. `class`, `slice`, `message`.
    pub key: String,
    /// Catalog key for the toolbar label, e.g. `diagram.add_class`.
    pub label_key: String,
    /// A short default description of what is added.
    pub description: String,
}

impl AddAction {
    pub(crate) fn new(key: &str, label_key: &str, description: &str) -> Self {
        Self {
            key: key.to_string(),
            label_key: label_key.to_string(),
            description: description.to_string(),
        }
    }
}

/// How a kind accepts a direction edit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DirectionStyle {
    /// The diagram header carries the direction (`flowchart LR`, `timeline TD`).
    Header,
    /// A `direction LR` statement is parsed by the renderer.
    Property,
    /// Either a property line or the header token works (Flowchart accepts both).
    HeaderOrProperty,
}

/// Whether the renderer draws a diagram title for this kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TitleCapability {
    /// A title statement is both written to source and drawn by the renderer.
    Editable,
    /// A title statement is preserved/edited in source only; the renderer ignores it.
    SourceOnly,
    /// The kind has no title statement.
    NotAvailable,
}

/// A syntax feature that is edited in the source box only, with the reason shown to the user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceOnlyFeature {
    pub key: String,
    pub description: String,
}

impl SourceOnlyFeature {
    pub(crate) fn new(key: &str, description: &str) -> Self {
        Self {
            key: key.to_string(),
            description: description.to_string(),
        }
    }
}

/// What selection geometry a kind exposes on the canvas or the list panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelectionKind {
    /// Renderer layout nodes can be clicked.
    NodeBox,
    /// Renderer routed edges can be clicked.
    EdgeRoute,
    /// A stable list row is always available (charts, message lists).
    ListRow,
    /// Typed chart geometry from `layout.diagram` is available (reserved for a later slice).
    ChartGeometry,
}

/// The complete editing capability description for one kind.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiagramCapabilities {
    pub kind: DiagramKind,
    pub family: DiagramFamily,
    pub add_item: Option<AddAction>,
    pub add_relation: bool,
    pub delete_selection: bool,
    pub direction: Option<DirectionStyle>,
    pub title: TitleCapability,
    pub editable_fields: Vec<String>,
    pub reorder: bool,
    pub source_only_features: Vec<SourceOnlyFeature>,
    pub selection_geometry: Vec<SelectionKind>,
}

impl DiagramCapabilities {
    pub fn source_only(&self, key: &str) -> bool {
        self.source_only_features.iter().any(|f| f.key == key)
    }

    pub fn supports_node_edits(&self) -> bool {
        self.add_item.is_some() || self.add_relation || self.delete_selection
    }
}

fn caps(kind: DiagramKind) -> DiagramCapabilities {
    use DiagramFamily as F;
    use SelectionKind as S;
    let (
        family,
        add_key,
        add_label,
        add_desc,
        relation,
        delete,
        direction,
        title,
        fields,
        reorder,
        source_only,
        geometry,
    ) = match kind {
        DiagramKind::Flowchart => (
            F::Flowchart,
            Some("node"),
            "diagram.add_node",
            "node",
            true,
            true,
            Some(DirectionStyle::HeaderOrProperty),
            TitleCapability::SourceOnly,
            vec!["label", "shape"],
            false,
            vec![
                (
                    "subgraphs",
                    "Flowchart subgraphs and v13-only shapes are edited in the source box",
                ),
                (
                    "ampersand",
                    "Statements that join nodes with '&' are edited in the source box",
                ),
            ],
            vec![S::NodeBox, S::EdgeRoute],
        ),
        DiagramKind::Class => (
            F::GraphRelation,
            Some("class"),
            "diagram.add_class",
            "class",
            true,
            true,
            Some(DirectionStyle::Property),
            TitleCapability::NotAvailable,
            vec!["label", "annotation", "member"],
            false,
            vec![
                (
                    "namespaces",
                    "Class namespaces are edited in the source box",
                ),
                ("notes", "Class notes are edited in the source box"),
                (
                    "styles",
                    "Class styles and classDef lines are edited in the source box",
                ),
            ],
            vec![S::NodeBox, S::EdgeRoute, S::ListRow],
        ),
        DiagramKind::State => (
            F::GraphRelation,
            Some("state"),
            "diagram.add_state",
            "state",
            true,
            true,
            Some(DirectionStyle::Property),
            TitleCapability::NotAvailable,
            vec!["label", "description", "kind"],
            false,
            vec![
                (
                    "composites",
                    "State composites and regions are edited in the source box",
                ),
                (
                    "stereotype",
                    "Custom state stereotypes are preserved in source",
                ),
            ],
            vec![S::NodeBox, S::EdgeRoute, S::ListRow],
        ),
        DiagramKind::Er => (
            F::Schema,
            Some("entity"),
            "diagram.add_entity",
            "entity",
            true,
            true,
            Some(DirectionStyle::Property),
            TitleCapability::NotAvailable,
            vec!["name", "attribute", "relationship"],
            false,
            vec![
                (
                    "aliases",
                    "ER entity aliases and subgraphs are edited in the source box",
                ),
                (
                    "styles",
                    "ER styles and classDef lines are edited in the source box",
                ),
            ],
            vec![S::NodeBox, S::EdgeRoute, S::ListRow],
        ),
        DiagramKind::Requirement => (
            F::GraphRelation,
            Some("requirement"),
            "diagram.add_requirement",
            "requirement",
            true,
            true,
            Some(DirectionStyle::Property),
            TitleCapability::NotAvailable,
            vec![
                "kind",
                "id",
                "text",
                "risk",
                "verifyMethod",
                "type",
                "docref",
            ],
            false,
            vec![(
                "styles",
                "Requirement styles and classDef lines are edited in the source box",
            )],
            vec![S::NodeBox, S::EdgeRoute, S::ListRow],
        ),
        DiagramKind::Mindmap => (
            F::Flowchart,
            Some("child"),
            "diagram.add_child",
            "mindmap node",
            false,
            true,
            None,
            TitleCapability::NotAvailable,
            vec!["label", "shape"],
            false,
            vec![
                (
                    "icons",
                    "Mindmap icon and class decorations are preserved in source",
                ),
                (
                    "custom-shapes",
                    "Cloud and bang mindmap shapes are edited in the source box",
                ),
                (
                    "move",
                    "Moving mindmap nodes between parents is done in the source box",
                ),
            ],
            vec![S::NodeBox, S::EdgeRoute, S::ListRow],
        ),
        DiagramKind::Sequence => (
            F::Sequence,
            Some("message"),
            "diagram.add_message",
            "message",
            false,
            true,
            None,
            TitleCapability::NotAvailable,
            vec!["participant", "message", "note", "autonumber"],
            true,
            vec![
                (
                    "frames",
                    "Sequence frames and sections are edited in the source box",
                ),
                ("boxes", "Sequence boxes are edited in the source box"),
            ],
            vec![S::NodeBox, S::EdgeRoute, S::ListRow],
        ),
        DiagramKind::Pie => (
            F::Chart,
            Some("slice"),
            "diagram.add_slice",
            "slice",
            false,
            true,
            None,
            TitleCapability::Editable,
            vec!["title", "showData", "label", "value"],
            false,
            vec![],
            vec![S::ListRow, S::ChartGeometry],
        ),
        DiagramKind::Quadrant => (
            F::Chart,
            Some("point"),
            "diagram.add_point",
            "point",
            false,
            true,
            None,
            TitleCapability::Editable,
            vec!["title", "x-axis", "y-axis", "quadrant", "label", "x", "y"],
            false,
            vec![(
                "styles",
                "Quadrant point styles and classDef lines are edited in the source box",
            )],
            vec![S::ListRow, S::ChartGeometry],
        ),
        DiagramKind::XYChart => (
            F::Chart,
            Some("series"),
            "diagram.add_series",
            "series",
            false,
            true,
            None,
            TitleCapability::Editable,
            vec!["title", "x-axis", "y-axis", "kind", "label", "values"],
            false,
            vec![
                (
                    "orientation",
                    "xychart orientation is edited in the source box",
                ),
                (
                    "point-labels",
                    "XY chart point labels are edited in the source box",
                ),
                (
                    "x-range",
                    "Numeric x-axis ranges are edited in the source box",
                ),
            ],
            vec![S::ListRow, S::ChartGeometry],
        ),
        DiagramKind::Gantt => (
            F::Data,
            Some("task"),
            "diagram.add_task",
            "task",
            false,
            true,
            None,
            TitleCapability::Editable,
            vec![
                "title", "section", "label", "id", "start", "duration", "after", "status",
            ],
            false,
            vec![
                (
                    "settings",
                    "Gantt dateFormat, axisFormat, tickInterval, excludes and todayMarker are edited in the source box and are not drawn by the renderer",
                ),
                ("click", "Gantt click links are edited in the source box"),
                (
                    "unknown-tokens",
                    "Unrecognized task detail tokens are preserved in source",
                ),
            ],
            vec![S::ListRow, S::ChartGeometry],
        ),
        DiagramKind::Timeline => (
            F::Data,
            Some("period"),
            "diagram.add_period",
            "period",
            false,
            true,
            Some(DirectionStyle::Header),
            TitleCapability::Editable,
            vec!["title", "direction", "section", "time", "events"],
            false,
            vec![(
                "standalone-events",
                "Standalone ': event' timeline lines are preserved in source; the renderer does not draw them",
            )],
            vec![S::ListRow, S::ChartGeometry],
        ),
        DiagramKind::Journey => (
            F::Data,
            Some("task"),
            "diagram.add_task",
            "task",
            false,
            true,
            None,
            TitleCapability::Editable,
            vec!["title", "section", "label", "score", "actors"],
            false,
            vec![],
            vec![S::NodeBox, S::ListRow, S::ChartGeometry],
        ),
        DiagramKind::GitGraph => (
            F::GraphRelation,
            Some("commit"),
            "diagram.add_commit",
            "commit",
            false,
            true,
            Some(DirectionStyle::Property),
            TitleCapability::SourceOnly,
            vec!["commit", "branch", "merge", "checkout", "direction"],
            false,
            vec![
                (
                    "cherry-pick",
                    "GitGraph cherry-pick is edited in the source box; the renderer ignores it",
                ),
                (
                    "branch-delete",
                    "Deleting a GitGraph branch is edited in the source box",
                ),
                (
                    "title",
                    "GitGraph title is edited in the source box; the renderer does not draw it",
                ),
                (
                    "branch-order",
                    "GitGraph branch order is edited in the source box; the renderer treats order text as part of the branch name",
                ),
            ],
            vec![S::NodeBox, S::EdgeRoute, S::ListRow],
        ),
        DiagramKind::C4 => (
            F::GraphRelation,
            None::<&str>,
            "",
            "",
            false,
            false,
            None,
            TitleCapability::SourceOnly,
            vec![],
            false,
            vec![
                (
                    "editing",
                    "C4 structured editing is source-only in this build; the source box and preview are available",
                ),
                (
                    "title",
                    "C4 title, accTitle and accDescr lines are edited in the source box",
                ),
                (
                    "layout",
                    "C4 UpdateLayoutConfig and style tuples are edited in the source box",
                ),
            ],
            vec![S::NodeBox, S::EdgeRoute, S::ListRow],
        ),
        DiagramKind::Sankey => (
            F::Data,
            Some("link"),
            "diagram.add_link",
            "flow link",
            false,
            true,
            None,
            TitleCapability::NotAvailable,
            vec!["from", "to", "value"],
            false,
            vec![(
                "csv-limits",
                "Sankey fields that need CSV quoting beyond simple commas are edited in the source box",
            )],
            vec![S::NodeBox, S::EdgeRoute, S::ListRow],
        ),
        DiagramKind::Block => (
            F::Board,
            None::<&str>,
            "",
            "",
            false,
            false,
            None,
            TitleCapability::SourceOnly,
            vec![],
            false,
            vec![
                (
                    "editing",
                    "Block structured editing is source-only in this build; the source box and preview are available",
                ),
                (
                    "composites",
                    "Block composites and named groups are edited in the source box; the renderer skips their inner nodes",
                ),
                ("block-arrows", "Block arrows are edited in the source box"),
            ],
            vec![S::NodeBox, S::EdgeRoute, S::ListRow],
        ),
        DiagramKind::Packet => (
            F::Data,
            Some("field"),
            "diagram.add_field",
            "packet field",
            false,
            true,
            None,
            TitleCapability::SourceOnly,
            vec!["label", "width", "range"],
            false,
            vec![
                (
                    "title",
                    "Packet title is edited in the source box; the renderer ignores it",
                ),
                (
                    "plus-width",
                    "The renderer draws '+width' syntax literally; editing rewrites explicit ranges",
                ),
            ],
            vec![S::NodeBox, S::ListRow],
        ),
        DiagramKind::Kanban => (
            F::Board,
            Some("card"),
            "diagram.add_card",
            "card",
            false,
            true,
            None,
            TitleCapability::NotAvailable,
            vec!["column", "card", "label", "meta"],
            true,
            vec![
                (
                    "decorations",
                    "Kanban icon and class decoration lines are preserved and move with their card",
                ),
                (
                    "metadata",
                    "Kanban metadata is edited as validated raw text",
                ),
            ],
            vec![S::NodeBox, S::EdgeRoute, S::ListRow],
        ),
        DiagramKind::Architecture => (
            F::GraphRelation,
            Some("service"),
            "diagram.add_service",
            "service",
            true,
            true,
            None,
            TitleCapability::SourceOnly,
            vec!["id", "label", "icon", "parent", "edge", "ports", "arrows"],
            false,
            vec![
                (
                    "edge-labels",
                    "Architecture edge labels are edited in the source box; the renderer drops them",
                ),
                (
                    "align",
                    "Architecture align lines and title are edited in the source box",
                ),
                (
                    "text-icons",
                    "Quoted architecture text icons are edited in the source box",
                ),
            ],
            vec![S::NodeBox, S::EdgeRoute, S::ListRow],
        ),
        DiagramKind::Radar => (
            F::Chart,
            Some("curve"),
            "diagram.add_curve",
            "radar curve",
            false,
            true,
            None,
            TitleCapability::SourceOnly,
            vec!["axis", "curve", "values"],
            false,
            vec![
                (
                    "renderer",
                    "mermaid-rs-renderer 0.3.1 draws radar curves as legend nodes, not a radar polygon",
                ),
                (
                    "title",
                    "Radar title is edited in the source box; the renderer ignores it",
                ),
                (
                    "options",
                    "Radar showLegend, ticks, min, max and graticule options are edited in the source box",
                ),
            ],
            vec![S::NodeBox, S::ListRow],
        ),
        DiagramKind::Treemap => (
            F::Data,
            Some("leaf"),
            "diagram.add_leaf",
            "treemap row",
            false,
            true,
            None,
            TitleCapability::SourceOnly,
            vec!["label", "value"],
            false,
            vec![
                (
                    "title",
                    "Treemap title is edited in the source box; the renderer parses it as a node",
                ),
                (
                    "styles",
                    "Treemap classDef and style lines are edited in the source box",
                ),
                ("move", "Moving treemap rows is edited in the source box"),
            ],
            vec![S::NodeBox, S::EdgeRoute, S::ListRow],
        ),
        DiagramKind::ZenUML => (
            F::Sequence,
            Some("message"),
            "diagram.add_message",
            "message",
            false,
            true,
            None,
            TitleCapability::SourceOnly,
            vec!["message", "style"],
            false,
            vec![
                (
                    "control-flow",
                    "ZenUML control flow and nesting are edited in the source box",
                ),
                (
                    "annotations",
                    "ZenUML annotators, aliases, declarations and comments are edited in the source box",
                ),
                (
                    "title",
                    "ZenUML title is edited in the source box; the renderer ignores it",
                ),
            ],
            vec![S::NodeBox, S::EdgeRoute, S::ListRow],
        ),
    };
    DiagramCapabilities {
        kind,
        family,
        add_item: add_key.map(|key| AddAction::new(key, add_label, add_desc)),
        add_relation: relation,
        delete_selection: delete,
        direction,
        title,
        editable_fields: fields.into_iter().map(str::to_string).collect(),
        reorder,
        source_only_features: source_only
            .into_iter()
            .map(|(key, description)| SourceOnlyFeature::new(key, description))
            .collect(),
        selection_geometry: geometry,
    }
}

/// The base capability description for a kind, before source-specific notices are added.
pub fn capabilities(kind: DiagramKind) -> DiagramCapabilities {
    caps(kind)
}

/// Capabilities for a parsed document, including notices detected from its source.
pub fn capabilities_for_source(kind: DiagramKind, source: &str) -> DiagramCapabilities {
    let mut result = caps(kind);
    crate::kinds::add_source_capabilities(kind, source, &mut result);
    result
}

/// Human-readable kind name used in diagnostics and log lines.
pub fn kind_name(kind: DiagramKind) -> &'static str {
    match kind {
        DiagramKind::Flowchart => "flowchart",
        DiagramKind::Class => "class diagram",
        DiagramKind::State => "state diagram",
        DiagramKind::Sequence => "sequence diagram",
        DiagramKind::Er => "ER diagram",
        DiagramKind::Pie => "pie chart",
        DiagramKind::Mindmap => "mindmap",
        DiagramKind::Journey => "journey",
        DiagramKind::Timeline => "timeline",
        DiagramKind::Gantt => "Gantt",
        DiagramKind::Requirement => "requirement diagram",
        DiagramKind::GitGraph => "GitGraph",
        DiagramKind::C4 => "C4 diagram",
        DiagramKind::Sankey => "Sankey",
        DiagramKind::Quadrant => "quadrant chart",
        DiagramKind::ZenUML => "ZenUML",
        DiagramKind::Block => "block diagram",
        DiagramKind::Packet => "packet diagram",
        DiagramKind::Kanban => "kanban board",
        DiagramKind::Architecture => "architecture diagram",
        DiagramKind::Radar => "radar chart",
        DiagramKind::Treemap => "treemap",
        DiagramKind::XYChart => "XY chart",
    }
}

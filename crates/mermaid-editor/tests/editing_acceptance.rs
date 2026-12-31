//! Acceptance tests for the per-kind native Mermaid editing slices (guimermaid ticket, P0/P1/P2/P3).

use std::panic::{AssertUnwindSafe, catch_unwind};

use regolith_markdown_mermaid_editor::*;

fn apply(source: &str, edit: Edit) -> ApplyResult {
    apply_edit(source, &edit).unwrap_or_else(|err| panic!("edit {edit:?} failed: {err}"))
}

fn check_round_trip(source: &str, edit: Edit) -> ApplyResult {
    let result = apply(source, edit);
    assert_eq!(apply_source_edits(source, &result.edits), result.source);
    assert!(!result.edits.is_empty());
    assert!(!result.description.is_empty());
    let reparsed = parse(&result.source)
        .unwrap_or_else(|err| panic!("reparse failed: {err}\n{}", result.source));
    assert_eq!(reparsed.kind, parse(source).expect("source parses").kind);
    result
}

fn apply_kind(source: &str, edit: KindEdit) -> ApplyResult {
    check_round_trip(source, Edit::Kind(edit))
}

#[test]
fn req_dgm_6_capability_matrix_is_reported_for_all_twenty_three_kinds() {
    assert_eq!(ALL_KINDS.len(), 23);
    for kind in ALL_KINDS {
        let caps = capabilities(kind);
        assert_eq!(caps.kind, kind, "capability kind matches");
        assert!(!caps.family.key().is_empty());
        let diagram = match parse(corpus_source(kind)) {
            Ok(diagram) => diagram,
            Err(err) => panic!("corpus for {kind:?} did not parse: {err}"),
        };
        assert_eq!(diagram.kind, kind);
        assert_eq!(diagram.details().kind(), kind);
        assert_eq!(diagram.capabilities().kind, kind);
        let _ = diagram.details().items();
    }
    let flow = capabilities(DiagramKind::Flowchart);
    assert!(flow.add_item.is_some());
    assert!(flow.add_relation);
    assert!(flow.direction.is_some());
    assert_eq!(flow.title, TitleCapability::SourceOnly);
    assert!(supports_source_node_edits(DiagramKind::Flowchart));
    assert!(!supports_source_node_edits(DiagramKind::Pie));
    assert!(!supports_source_node_edits(DiagramKind::C4));
    assert!(!supports_source_node_edits(DiagramKind::Block));

    let pie = capabilities(DiagramKind::Pie);
    assert_eq!(pie.family, DiagramFamily::Chart);
    assert_eq!(pie.add_item.as_ref().map(|a| a.key.as_str()), Some("slice"));
    assert_eq!(pie.title, TitleCapability::Editable);
    assert!(!pie.add_relation);

    let timeline = capabilities(DiagramKind::Timeline);
    assert_eq!(timeline.direction, Some(DirectionStyle::Header));
    assert_eq!(timeline.title, TitleCapability::Editable);

    let c4 = capabilities(DiagramKind::C4);
    assert!(c4.add_item.is_none());
    assert!(!c4.add_relation);
    assert!(c4.source_only("editing"));

    let block = capabilities(DiagramKind::Block);
    assert!(block.add_item.is_none());
    assert!(block.source_only("editing"));

    let zen = parse("zenuml\n  if (x) {\n    Alice->Bob: hi\n  }\n").unwrap();
    assert!(
        zen.capabilities()
            .source_only_features
            .iter()
            .any(|feature| feature.key == "detected-advanced"),
        "advanced ZenUML syntax is reported source-only"
    );
}

fn corpus_source(kind: DiagramKind) -> &'static str {
    match kind {
        DiagramKind::Flowchart => "flowchart TD\n  A[Start] --> B[End]\n",
        DiagramKind::Class => "classDiagram\n  class Animal\n  Animal <|-- Dog\n",
        DiagramKind::State => "stateDiagram-v2\n  [*] --> Idle\n  Idle --> Active : start\n",
        DiagramKind::Sequence => {
            "sequenceDiagram\n  participant A\n  participant B\n  A->>B: Hello\n"
        }
        DiagramKind::Er => "erDiagram\n  CUSTOMER ||--o{ ORDER : places\n",
        DiagramKind::Pie => "pie showData\n  title Pets\n  Dogs: 10\n  Cats: 5\n",
        DiagramKind::Mindmap => "mindmap\n  root((Root))\n    Child\n",
        DiagramKind::Journey => "journey\n  title Trip\n  section Day 1\n    Walk: 4: Me\n",
        DiagramKind::Timeline => "timeline\n  title History\n  2020 : Launch\n  2021 : Growth\n",
        DiagramKind::Gantt => {
            "gantt\n  title Plan\n  dateFormat YYYY-MM-DD\n  section Work\n  Build: a1, 2020-01-01, 3d\n"
        }
        DiagramKind::Requirement => {
            "requirementDiagram\n  requirement r1 {\n    id: 1\n    text: Must work\n    risk: medium\n    verifyMethod: test\n  }\n"
        }
        DiagramKind::GitGraph => "gitGraph\n  commit id:\"a\"\n  commit id:\"b\"\n",
        DiagramKind::C4 => {
            "C4Context\n  Person(user, \"User\")\n  System(sys, \"System\")\n  Rel(user, sys, \"uses\")\n"
        }
        DiagramKind::Sankey => "sankey-beta\n  A, B, 10\n  B, C, 5\n",
        DiagramKind::Quadrant => {
            "quadrantChart\n  title Tech\n  x-axis Low --> High\n  y-axis Low --> High\n  quadrant-1 Win\n  A: 0.8, 0.7\n"
        }
        DiagramKind::ZenUML => "zenuml\n  title Flow\n  Alice->Bob: Hi\n",
        DiagramKind::Block => "block-beta\n  A --> B\n  B --> C\n",
        DiagramKind::Packet => "packet\n  0-3: \"Version\"\n  4-7: \"IHL\"\n",
        DiagramKind::Kanban => "kanban\n  todo[To Do]\n    t1[Task]\n",
        DiagramKind::Architecture => {
            "architecture-beta\n  service web(icon)[Web]\n  service db(icon)[DB]\n  web:R --> L:db\n"
        }
        DiagramKind::Radar => "radar-beta\n  axis Speed, Quality\n  curve Alpha {3, 4}\n",
        DiagramKind::Treemap => "treemap-beta\n  Root: 100\n    Child: 60\n",
        DiagramKind::XYChart => {
            "xychart-beta\n  title Sales\n  x-axis Q1, Q2\n  y-axis Units\n  bar [10, 20]\n"
        }
    }
}

#[test]
fn req_dgm_6_flowchart_capabilities_forms_and_defaults_round_trip() {
    let source = "flowchart TD\n  A[Start] --> B[End]\n";
    let diagram = parse(source).unwrap();
    let caps = diagram.capabilities();
    assert_eq!(caps.add_item.as_ref().map(|a| a.key.as_str()), Some("node"));
    let form = diagram.selection_form("A").expect("node form");
    assert_eq!(form.value("label"), Some("Start"));
    let edited = diagram
        .apply_form("A", &[("label".to_string(), "Begin".to_string())])
        .expect("form applies");
    assert_eq!(
        parse(&edited.source).unwrap().node("A").unwrap().label,
        "Begin"
    );
    assert!(edited.source.contains("flowchart TD\n"));

    let added = diagram.default_add_edit(Some("A")).expect("default add");
    let result = check_round_trip(source, added);
    assert!(result.description.starts_with("add node n"));
    assert!(
        parse(source)
            .unwrap()
            .default_add_relation_edit(Some("A"))
            .is_none(),
        "adding an edge must not blindly link two arbitrary nodes"
    );
    let connected = parse(source)
        .unwrap()
        .default_connected_add_edit(Some("A"))
        .expect("connected add from the selected node");
    let result = check_round_trip(source, connected);
    assert!(result.description.starts_with("add node n"));
    assert!(result.description.contains("connected to A"));
    let deleted = parse(source).unwrap().default_delete_edit("A").unwrap();
    check_round_trip(source, deleted);
}

#[test]
fn req_dgm_6_add_connected_node_spawns_a_connected_node_in_one_edit() {
    let source = "flowchart TD\r\n  %% keep this comment\r\n  A[Start] --> B[End]\r\n";
    let diagram = parse(source).unwrap();
    let edit = diagram
        .default_connected_add_edit(Some("A"))
        .expect("connected add");
    match &edit {
        Edit::AddConnectedNode { from, id, .. } => {
            assert_eq!(from, "A");
            assert_eq!(id, "n2");
        }
        other => panic!("expected AddConnectedNode, got {other:?}"),
    }
    let result = check_round_trip(source, edit);
    assert_eq!(result.description, "add node n2 connected to A");
    assert!(result.source.contains("%% keep this comment"));
    assert!(result.source.contains("\r\n"), "CRLF line endings stay");
    assert!(result.source.contains("A --> n2[New node]"));
    let after = parse(&result.source).unwrap();
    let node = after.node("n2").expect("new node is drawn");
    assert_eq!(node.label, "New node");
    assert!(
        after
            .edges
            .iter()
            .any(|edge| edge.from == "A" && edge.to == "n2")
    );
    assert!(
        after
            .edges
            .iter()
            .any(|edge| edge.from == "A" && edge.to == "B"),
        "the source keeps its old edges too"
    );
    let missing = apply_edit(
        source,
        &Edit::AddConnectedNode {
            from: "missing".to_string(),
            id: "X".to_string(),
            label: "X".to_string(),
            shape: NodeShape::Rectangle,
        },
    );
    assert!(missing.is_err(), "a missing source node is an error");
    let duplicate = apply_edit(
        source,
        &Edit::AddConnectedNode {
            from: "A".to_string(),
            id: "B".to_string(),
            label: "B".to_string(),
            shape: NodeShape::Rectangle,
        },
    );
    assert!(duplicate.is_err(), "an existing node id is refused");
}

#[test]
fn req_dgm_6_connected_node_edit_applies_to_every_relation_kind() {
    let cases = [
        ("flowchart TD\n  A --> B\n", "A"),
        (
            "classDiagram\n  class Animal\n  Animal <|-- Dog\n",
            "Animal",
        ),
        (
            "stateDiagram-v2\n  [*] --> Idle\n  Idle --> Active : start\n",
            "Idle",
        ),
        ("erDiagram\n  CUSTOMER ||--o{ ORDER : places\n", "CUSTOMER"),
        (
            "requirementDiagram\n  requirement r1 {\n    id: 1\n    text: Must work\n    risk: medium\n    verifyMethod: test\n  }\n",
            "r1",
        ),
        (
            "architecture-beta\n  service web(icon)[Web]\n  service db(icon)[DB]\n  web:R --> L:db\n",
            "web",
        ),
    ];
    for (source, from) in cases {
        let diagram = parse(source).unwrap_or_else(|e| panic!("{source}: {e}"));
        let edit = diagram
            .default_connected_add_edit(Some(from))
            .unwrap_or_else(|| panic!("no connected add for {:?} from {from}", diagram.kind));
        let Edit::AddConnectedNode { id, .. } = &edit else {
            panic!("expected AddConnectedNode for {:?}", diagram.kind);
        };
        let new_id = id.clone();
        let result = check_round_trip(source, edit);
        let after = parse(&result.source)
            .unwrap_or_else(|e| panic!("{:?} reparse: {e}\n{}", diagram.kind, result.source));
        assert!(
            after.node(&new_id).is_some() || after.details().has_key(&new_id),
            "{:?} did not create node {new_id}:\n{}",
            diagram.kind,
            result.source
        );
        let edge_present = after
            .edges
            .iter()
            .any(|edge| edge.from == from && edge.to == new_id)
            || after.details().items().iter().any(|item| {
                let edge_from = item.field("from").or_else(|| item.field("left"));
                let edge_to = item.field("to").or_else(|| item.field("right"));
                edge_from == Some(from) && edge_to == Some(new_id.as_str())
            });
        assert!(
            edge_present,
            "{:?} did not connect {from} -> {new_id}:\n{}",
            diagram.kind, result.source
        );
    }
}

#[test]
fn req_dgm_6_class_edits_keep_comments_and_relations() {
    let source = "---\ntitle: class\n---\nclassDiagram\n  %% keep this comment\n  class Animal\n  Animal <|-- Dog\n";
    let base = parse(source).unwrap();
    let result = apply_kind(
        source,
        KindEdit::Class(ClassEdit::AddClass {
            id: "Invoice".into(),
            label: "Invoice".into(),
        }),
    );
    assert!(result.source.contains("%% keep this comment"));
    let diagram = parse(&result.source).unwrap();
    assert!(diagram.details().item("Invoice").is_some());

    let renamed = apply_kind(
        &result.source,
        KindEdit::Class(ClassEdit::RenameClassLabel {
            id: "Invoice".into(),
            label: "Billing invoice".into(),
        }),
    );
    assert!(
        renamed
            .source
            .contains("class \"Billing invoice\" as Invoice")
    );
    assert!(renamed.source.contains("%% keep this comment"));

    let with_member = apply_kind(
        &renamed.source,
        KindEdit::Class(ClassEdit::AddMember {
            class: "Invoice".into(),
            member: "+total: float".into(),
            kind: MemberKind::Attribute,
        }),
    );
    let member_edit = apply_kind(
        &with_member.source,
        KindEdit::Class(ClassEdit::EditMember {
            class: "Invoice".into(),
            index: 0,
            member: "+amount: float".into(),
        }),
    );
    let member_delete = apply_kind(
        &member_edit.source,
        KindEdit::Class(ClassEdit::DeleteMember {
            class: "Invoice".into(),
            index: 0,
        }),
    );
    assert!(!member_delete.source.contains("+amount"));
    assert!(member_delete.source.contains("Billing invoice"));

    let relation = apply_kind(
        source,
        KindEdit::Class(ClassEdit::AddRelation {
            from: "Dog".into(),
            to: "Animal".into(),
            kind: ClassRelationKind::Composition,
            label: Some("owns".into()),
            from_multiplicity: Some("1".into()),
            to_multiplicity: Some("many".into()),
        }),
    );
    assert!(relation.source.contains("*--"));
    let relation_view = parse(&relation.source).unwrap();
    let DiagramDetails::Class(view) = relation_view.details() else {
        panic!("class view");
    };
    let last = view.relations.last().unwrap();
    assert_eq!(last.from, "Dog");
    assert_eq!(last.to, "Animal");
    assert_eq!(last.label.as_deref(), Some("owns"));
    assert_eq!(last.from_multiplicity.as_deref(), Some("1"));
    assert_eq!(last.to_multiplicity.as_deref(), Some("many"));
    let kind_edit = apply_kind(
        &relation.source,
        KindEdit::Class(ClassEdit::SetRelationKind {
            index: last.index,
            kind: ClassRelationKind::Aggregation,
        }),
    );
    assert!(kind_edit.source.contains("o--"));
    let mult_edit = apply_kind(
        &relation.source,
        KindEdit::Class(ClassEdit::SetRelationMultiplicity {
            index: last.index,
            from: Some("0..1".into()),
            to: Some("1..*".into()),
        }),
    );
    assert!(mult_edit.source.contains("\"0..1\""));
    let annotation = apply_kind(
        source,
        KindEdit::Class(ClassEdit::SetClassAnnotation {
            id: "Animal".into(),
            annotation: "abstract".into(),
        }),
    );
    assert!(annotation.source.contains("<<abstract>>"));

    let deleted = apply_kind(
        source,
        KindEdit::Class(ClassEdit::DeleteClass { id: "Dog".into() }),
    );
    assert!(!deleted.source.contains("Animal <|-- Dog"));
    assert!(deleted.source.contains("class Animal"));
    assert!(deleted.source.contains("%% keep this comment"));

    let duplicate = apply_edit(
        source,
        &Edit::Kind(KindEdit::Class(ClassEdit::AddClass {
            id: "Animal".into(),
            label: "Again".into(),
        })),
    )
    .unwrap_err();
    assert_eq!(duplicate.kind, ErrorKind::InvalidEdit);
    let missing = apply_edit(
        source,
        &Edit::Kind(KindEdit::Class(ClassEdit::DeleteClass {
            id: "Nope".into(),
        })),
    )
    .unwrap_err();
    assert_eq!(missing.kind, ErrorKind::NotFound);
    let _ = base;
}

#[test]
fn req_dgm_6_state_flat_edits_preserve_composites_and_notes() {
    let source = "stateDiagram-v2\n  %% keep comment\n  state \"Idle\" as Idle\n  Idle : waiting\n  state Busy\n  Idle --> Busy : go\n  state Composite {\n    One --> Two\n  }\n";
    let added = apply_kind(
        source,
        KindEdit::State(StateEdit::AddState {
            id: "Done".into(),
            label: Some("Finished".into()),
        }),
    );
    assert!(added.source.contains("state \"Finished\" as Done"));
    assert!(added.source.contains("state Composite {"));
    let renamed = apply_kind(
        &added.source,
        KindEdit::State(StateEdit::RenameState {
            id: "Done".into(),
            label: "All done".into(),
        }),
    );
    assert!(renamed.source.contains("state \"All done\" as Done"));
    let desc = apply_kind(
        &renamed.source,
        KindEdit::State(StateEdit::AddDescription {
            id: "Done".into(),
            text: "complete".into(),
        }),
    );
    assert!(desc.source.contains("Done : complete"));
    let desc_edit = apply_kind(
        &desc.source,
        KindEdit::State(StateEdit::EditDescription {
            id: "Done".into(),
            index: 0,
            text: "finished".into(),
        }),
    );
    assert!(desc_edit.source.contains("Done : finished"));
    let desc_delete = apply_kind(
        &desc_edit.source,
        KindEdit::State(StateEdit::DeleteDescription {
            id: "Idle".into(),
            index: 0,
        }),
    );
    assert!(!desc_delete.source.contains("Idle : waiting"));
    let kind = apply_kind(
        &desc_delete.source,
        KindEdit::State(StateEdit::SetStateKind {
            id: "Busy".into(),
            kind: StateKind::Choice,
        }),
    );
    assert!(kind.source.contains("<<choice>>"));
    let note = apply_kind(
        &kind.source,
        KindEdit::State(StateEdit::AddNote {
            target: "Busy".into(),
            side: StateNoteSide::Right,
            text: "check this".into(),
        }),
    );
    assert!(note.source.contains("note right of Busy : check this"));
    let note_edit = apply_kind(
        &note.source,
        KindEdit::State(StateEdit::SetNoteText {
            index: 0,
            text: "checked".into(),
        }),
    );
    assert!(note_edit.source.contains("note right of Busy : checked"));
    let transition = apply_kind(
        &note_edit.source,
        KindEdit::State(StateEdit::AddTransition {
            from: StateEndpoint::Start,
            to: StateEndpoint::State("Idle".into()),
            label: Some("boot".into()),
            dotted: false,
        }),
    );
    assert!(transition.source.contains("[*] --> Idle : boot"));
    let last_transition = {
        let diagram = parse(&transition.source).unwrap();
        let DiagramDetails::State(view) = diagram.details() else {
            panic!("state view");
        };
        view.transitions.last().unwrap().index
    };
    let dotted = apply_kind(
        &transition.source,
        KindEdit::State(StateEdit::SetTransitionStyle {
            index: 1,
            dotted: true,
        }),
    );
    assert!(dotted.source.contains("..>"));
    let labelled = apply_kind(
        &dotted.source,
        KindEdit::State(StateEdit::SetTransitionLabel {
            index: 1,
            label: Some("boot fast".into()),
        }),
    );
    assert!(labelled.source.contains("boot fast"));
    let deleted = apply_kind(
        &labelled.source,
        KindEdit::State(StateEdit::DeleteState { id: "Busy".into() }),
    );
    assert!(!deleted.source.contains("Busy"));
    assert!(deleted.source.contains("state Composite {"));
    assert!(deleted.source.contains("One --> Two"));
    let note_delete = apply_kind(
        &note.source,
        KindEdit::State(StateEdit::DeleteNote { index: 0 }),
    );
    assert!(!note_delete.source.contains("note right of Busy"));
    let _ = last_transition;
}

#[test]
fn req_dgm_6_er_edits_attributes_relations_and_delete() {
    let source = "erDiagram\n  %% comment\n  CUSTOMER ||--o{ ORDER : places\n";
    let entity = apply_kind(
        source,
        KindEdit::Er(ErEdit::AddEntity {
            name: "INVOICE".into(),
        }),
    );
    let attribute = apply_kind(
        &entity.source,
        KindEdit::Er(ErEdit::AddAttribute {
            entity: "INVOICE".into(),
            attr_type: "string".into(),
            name: "number".into(),
            keys: vec!["PK".into()],
            comment: Some("the invoice number".into()),
        }),
    );
    assert!(attribute.source.contains("INVOICE {"));
    assert!(
        attribute
            .source
            .contains("string number PK \"the invoice number\"")
    );
    let attr_edit = apply_kind(
        &attribute.source,
        KindEdit::Er(ErEdit::EditAttribute {
            entity: "INVOICE".into(),
            index: 0,
            attr_type: "int".into(),
            name: "number".into(),
            keys: vec!["PK".into(), "UK".into()],
            comment: None,
        }),
    );
    assert!(attr_edit.source.contains("int number PK, UK"));
    let attr_delete = apply_kind(
        &attr_edit.source,
        KindEdit::Er(ErEdit::DeleteAttribute {
            entity: "INVOICE".into(),
            index: 0,
        }),
    );
    assert!(!attr_delete.source.contains("int number"));
    let relation = apply_kind(
        &attribute.source,
        KindEdit::Er(ErEdit::AddRelationship {
            left: "ORDER".into(),
            right: "INVOICE".into(),
            left_cardinality: ErCardinality::OneOrMany,
            right_cardinality: ErCardinality::ZeroOrOne,
            identifying: false,
            label: Some("billed by".into()),
        }),
    );
    assert!(relation.source.contains("|{..o|"));
    let relation_index = {
        let diagram = parse(&relation.source).unwrap();
        let DiagramDetails::Er(view) = diagram.details() else {
            panic!("er view");
        };
        view.relationships.last().unwrap().index
    };
    let rel_edit = apply_kind(
        &relation.source,
        KindEdit::Er(ErEdit::EditRelationship {
            index: relation_index,
            left: None,
            right: None,
            left_cardinality: Some(ErCardinality::One),
            right_cardinality: Some(ErCardinality::ZeroOrMany),
            identifying: Some(true),
            label: Some(Some("paid by".into())),
        }),
    );
    assert!(rel_edit.source.contains("--o{"));
    assert!(rel_edit.source.contains("paid by"));
    let renamed = apply_kind(
        &rel_edit.source,
        KindEdit::Er(ErEdit::RenameEntity {
            old: "INVOICE".into(),
            new: "BILL".into(),
        }),
    );
    assert!(renamed.source.contains("BILL"));
    assert!(renamed.source.contains("BILL {"));
    assert!(!renamed.source.contains("INVOICE"));
    let link_delete = apply_kind(
        &renamed.source,
        KindEdit::Er(ErEdit::DeleteRelationship { index: 0 }),
    );
    assert!(!link_delete.source.contains("CUSTOMER"));
    let entity_delete = apply_kind(
        &renamed.source,
        KindEdit::Er(ErEdit::DeleteEntity {
            name: "BILL".into(),
        }),
    );
    assert!(!entity_delete.source.contains("BILL"));
    assert!(!entity_delete.source.contains("paid by"));
    let dup = apply_edit(
        source,
        &Edit::Kind(KindEdit::Er(ErEdit::AddEntity {
            name: "CUSTOMER".into(),
        })),
    )
    .unwrap_err();
    assert_eq!(dup.kind, ErrorKind::InvalidEdit);
}

#[test]
fn req_dgm_6_requirement_edits_fields_relations_and_delete() {
    let source = "requirementDiagram\n  %% comment\n  requirement r1 {\n    id: 1\n    text: Must work\n    risk: medium\n    verifyMethod: test\n  }\n";
    let added = apply_kind(
        source,
        KindEdit::Requirement(RequirementEdit::AddRequirement {
            kind: RequirementKind::Functional,
            name: "r2".into(),
            id: "2".into(),
            text: "Fast".into(),
            risk: Risk::Low,
            verify_method: VerifyMethod::Analysis,
        }),
    );
    assert!(added.source.contains("functionalRequirement r2 {"));
    let field = apply_kind(
        &added.source,
        KindEdit::Requirement(RequirementEdit::EditField {
            name: "r1".into(),
            key: "risk".into(),
            value: "high".into(),
        }),
    );
    assert!(field.source.contains("risk: high"));
    let new_field = apply_kind(
        &field.source,
        KindEdit::Requirement(RequirementEdit::EditField {
            name: "r1".into(),
            key: "verifyMethod".into(),
            value: "inspection".into(),
        }),
    );
    assert!(new_field.source.contains("verifyMethod: inspection"));
    let kind_edit = apply_kind(
        &new_field.source,
        KindEdit::Requirement(RequirementEdit::SetRequirementKind {
            name: "r1".into(),
            kind: RequirementKind::Performance,
        }),
    );
    assert!(kind_edit.source.contains("performanceRequirement r1"));
    let element = apply_kind(
        &kind_edit.source,
        KindEdit::Requirement(RequirementEdit::AddElement {
            name: "e1".into(),
            type_label: "service".into(),
            docref: "doc-1".into(),
        }),
    );
    assert!(element.source.contains("element e1 {"));
    let relation = apply_kind(
        &element.source,
        KindEdit::Requirement(RequirementEdit::AddRelation {
            from: "r1".into(),
            to: "e1".into(),
            kind: RequirementRelation::Satisfies,
        }),
    );
    assert!(relation.source.contains("r1 - satisfies -> e1"));
    let rel_kind = apply_kind(
        &relation.source,
        KindEdit::Requirement(RequirementEdit::SetRelationKind {
            index: 0,
            kind: RequirementRelation::Verifies,
        }),
    );
    assert!(rel_kind.source.contains("- verifies ->"));
    let rel_delete = apply_kind(
        &rel_kind.source,
        KindEdit::Requirement(RequirementEdit::DeleteRelation { index: 0 }),
    );
    assert!(!rel_delete.source.contains("- verifies ->"));
    let refused = apply_edit(
        &relation.source,
        &Edit::Kind(KindEdit::Requirement(RequirementEdit::DeleteNode {
            name: "r1".into(),
            cascade: false,
        })),
    )
    .unwrap_err();
    assert_eq!(refused.kind, ErrorKind::InvalidEdit);
    let deleted = apply_kind(
        &relation.source,
        KindEdit::Requirement(RequirementEdit::DeleteNode {
            name: "r1".into(),
            cascade: true,
        }),
    );
    assert!(!deleted.source.contains("requirement r1"));
    assert!(!deleted.source.contains("satisfies"));
    assert!(deleted.source.contains("element e1"));
    let bad_risk = apply_edit(
        source,
        &Edit::Kind(KindEdit::Requirement(RequirementEdit::EditField {
            name: "r1".into(),
            key: "risk".into(),
            value: "extreme".into(),
        })),
    )
    .unwrap_err();
    assert_eq!(bad_risk.kind, ErrorKind::InvalidEdit);
}

#[test]
fn req_dgm_6_mindmap_tree_edits() {
    let source = "mindmap\n  %% comment\n  root((Root))\n    Child\n";
    let diagram = parse(source).unwrap();
    let DiagramDetails::Mindmap(view) = diagram.details() else {
        panic!("mindmap view");
    };
    let root_key = view.root.clone().expect("root key");
    let child_key = view.nodes[1].key.clone();
    let added = apply_kind(
        source,
        KindEdit::Mindmap(MindmapEdit::AddChild {
            parent: Some(root_key.clone()),
            label: "New child".into(),
            shape: MindmapShape::Rounded,
            id: None,
        }),
    );
    assert!(added.source.contains("    (New child)"));
    assert!(added.source.contains("%% comment"));
    let sibling = apply_kind(
        &added.source,
        KindEdit::Mindmap(MindmapEdit::AddSibling {
            after: child_key.clone(),
            label: "Sibling".into(),
            shape: MindmapShape::Rect,
            id: None,
        }),
    );
    assert!(sibling.source.contains("    [Sibling]"));
    let renamed = apply_kind(
        &sibling.source,
        KindEdit::Mindmap(MindmapEdit::RenameNode {
            key: child_key.clone(),
            label: "Renamed".into(),
        }),
    );
    assert!(renamed.source.contains("Renamed"));
    let shaped = apply_kind(
        &renamed.source,
        KindEdit::Mindmap(MindmapEdit::SetNodeShape {
            key: child_key.clone(),
            shape: MindmapShape::Hexagon,
        }),
    );
    assert!(shaped.source.contains("{{Renamed}}"));
    let deleted = apply_kind(
        &shaped.source,
        KindEdit::Mindmap(MindmapEdit::DeleteNode {
            key: child_key.clone(),
        }),
    );
    assert!(!deleted.source.contains("Renamed"));
    assert!(deleted.source.contains("Root"));
    let _ = root_key;
    let bad = apply_edit(
        source,
        &Edit::Kind(KindEdit::Mindmap(MindmapEdit::AddChild {
            parent: None,
            label: "line\nbreak".into(),
            shape: MindmapShape::Default,
            id: None,
        })),
    )
    .unwrap_err();
    assert_eq!(bad.kind, ErrorKind::InvalidEdit);
}

#[test]
fn req_dgm_6_sequence_core_edits_notes_and_reorder() {
    let source = "sequenceDiagram\n  %% comment\n  participant A\n  participant B\n  A->>B: Hello\n  B-->>A: Hi\n";
    let participant = apply_kind(
        source,
        KindEdit::Sequence(SequenceEdit::AddParticipant {
            id: "C".into(),
            label: Some("Charlie".into()),
            kind: ParticipantKind::Actor,
        }),
    );
    assert!(participant.source.contains("actor C as Charlie"));
    let message = apply_kind(
        &participant.source,
        KindEdit::Sequence(SequenceEdit::AddMessage {
            from: "A".into(),
            to: "C".into(),
            label: Some("Welcome".into()),
            style: MessageStyle::DottedArrow,
            activation: Activation::Activate,
        }),
    );
    assert!(message.source.contains("A-->>+C: Welcome"));
    let label_edit = apply_kind(
        &message.source,
        KindEdit::Sequence(SequenceEdit::SetMessageLabel {
            index: 2,
            label: Some("Welcome back".into()),
        }),
    );
    assert!(label_edit.source.contains("Welcome back"));
    let style_edit = apply_kind(
        &label_edit.source,
        KindEdit::Sequence(SequenceEdit::SetMessageStyle {
            index: 2,
            style: MessageStyle::SolidArrow,
        }),
    );
    assert!(style_edit.source.contains("A->>+C"));
    let activation_edit = apply_kind(
        &style_edit.source,
        KindEdit::Sequence(SequenceEdit::SetMessageActivation {
            index: 2,
            activation: Activation::Deactivate,
        }),
    );
    assert!(activation_edit.source.contains("A->>-C"));
    let note = apply_kind(
        &activation_edit.source,
        KindEdit::Sequence(SequenceEdit::AddNote {
            position: SequenceNotePosition::Over,
            targets: vec!["A".into(), "C".into()],
            text: "shared".into(),
        }),
    );
    assert!(note.source.contains("note over A, C : shared"));
    let note_text = apply_kind(
        &note.source,
        KindEdit::Sequence(SequenceEdit::SetNoteText {
            index: 0,
            text: "updated".into(),
        }),
    );
    assert!(note_text.source.contains("note over A, C : updated"));
    let moved = apply_kind(
        &note_text.source,
        KindEdit::Sequence(SequenceEdit::MoveMessage {
            index: 2,
            before: Some(0),
            after: None,
        }),
    );
    let moved_diagram = parse(&moved.source).unwrap();
    let DiagramDetails::Sequence(moved_view) = moved_diagram.details() else {
        panic!("sequence view");
    };
    assert_eq!(moved_view.messages[0].from, "A");
    assert_eq!(moved_view.messages[0].to, "C");
    let deleted_message = apply_kind(
        &note_text.source,
        KindEdit::Sequence(SequenceEdit::DeleteMessage { index: 1 }),
    );
    assert_eq!(deleted_message.source.matches("Hi").count(), 0);
    let deleted_note = apply_kind(
        &note_text.source,
        KindEdit::Sequence(SequenceEdit::DeleteNote { index: 0 }),
    );
    assert!(!deleted_note.source.contains("note over"));
    let auto = apply_kind(
        source,
        KindEdit::Sequence(SequenceEdit::SetAutonumber { value: Some(3) }),
    );
    assert!(auto.source.contains("autonumber 3"));
    let auto_off = apply_kind(
        &auto.source,
        KindEdit::Sequence(SequenceEdit::SetAutonumber { value: None }),
    );
    assert!(auto_off.source.contains("autonumber off"));
    let cascade = apply_kind(
        source,
        KindEdit::Sequence(SequenceEdit::DeleteParticipant { id: "B".into() }),
    );
    assert!(!cascade.source.contains("participant B"));
    assert!(!cascade.source.contains("Hello"));
    let unknown = apply_edit(
        source,
        &Edit::Kind(KindEdit::Sequence(SequenceEdit::AddMessage {
            from: "A".into(),
            to: "Nobody".into(),
            label: None,
            style: MessageStyle::SolidArrow,
            activation: Activation::None,
        })),
    )
    .unwrap_err();
    assert_eq!(unknown.kind, ErrorKind::InvalidEdit);
}

#[test]
fn req_dgm_6_chart_kinds_pie_quadrant_and_xychart() {
    let pie = "pie showData\n  title Pets\n  Dogs: 10\n  Cats: 5\n";
    let title = apply_kind(
        pie,
        KindEdit::Pie(PieEdit::SetTitle {
            title: "Animals".into(),
        }),
    );
    assert!(title.source.contains("title Animals"));
    let hidden = apply_kind(
        &title.source,
        KindEdit::Pie(PieEdit::SetShowData { on: false }),
    );
    assert!(!hidden.source.contains("showData"));
    let added = apply_kind(
        &title.source,
        KindEdit::Pie(PieEdit::AddSlice {
            label: "Birds".into(),
            value: 2.5,
        }),
    );
    assert!(added.source.contains("Birds: 2.5"));
    let relabel = apply_kind(
        &added.source,
        KindEdit::Pie(PieEdit::SetSliceLabel {
            index: 0,
            label: "Hounds".into(),
        }),
    );
    assert!(relabel.source.contains("Hounds: 10"));
    let revalue = apply_kind(
        &relabel.source,
        KindEdit::Pie(PieEdit::SetSliceValue {
            index: 0,
            value: 12.0,
        }),
    );
    assert!(revalue.source.contains("Hounds: 12"));
    let deleted = apply_kind(
        &revalue.source,
        KindEdit::Pie(PieEdit::DeleteSlice { index: 0 }),
    );
    assert!(!deleted.source.contains("Hounds"));
    assert!(deleted.source.contains("Cats: 5"));
    let negative = apply_edit(
        pie,
        &Edit::Kind(KindEdit::Pie(PieEdit::AddSlice {
            label: "Bad".into(),
            value: -1.0,
        })),
    )
    .unwrap_err();
    assert_eq!(negative.kind, ErrorKind::InvalidEdit);

    let quadrant = "quadrantChart\n  title Tech\n  x-axis Low --> High\n  y-axis Low --> High\n  quadrant-1 Win\n  A: 0.8, 0.7\n  classDef red fill:#f00\n";
    let axis = apply_kind(
        quadrant,
        KindEdit::Quadrant(QuadrantEdit::SetXAxis {
            left: "Cheap".into(),
            right: "Dear".into(),
        }),
    );
    assert!(axis.source.contains("x-axis Cheap --> Dear"));
    let y_axis = apply_kind(
        &axis.source,
        KindEdit::Quadrant(QuadrantEdit::SetYAxis {
            bottom: "Low".into(),
            top: "High".into(),
        }),
    );
    assert!(y_axis.source.contains("y-axis Low --> High"));
    let qlabel = apply_kind(
        &y_axis.source,
        KindEdit::Quadrant(QuadrantEdit::SetQuadrantLabel {
            index: 2,
            label: "Improve".into(),
        }),
    );
    assert!(qlabel.source.contains("quadrant-2 Improve"));
    let point = apply_kind(
        &qlabel.source,
        KindEdit::Quadrant(QuadrantEdit::AddPoint {
            label: "B".into(),
            x: 0.2,
            y: 0.3,
        }),
    );
    assert!(point.source.contains("B: [0.2, 0.3]"));
    let point_edit = apply_kind(
        &point.source,
        KindEdit::Quadrant(QuadrantEdit::EditPoint {
            index: 1,
            label: Some("C".into()),
            x: Some(0.4),
            y: None,
        }),
    );
    assert!(point_edit.source.contains("C: [0.4, 0.3]"));
    assert!(point_edit.source.contains("classDef red fill:#f00"));
    let point_delete = apply_kind(
        &point_edit.source,
        KindEdit::Quadrant(QuadrantEdit::DeletePoint { index: 0 }),
    );
    assert!(!point_delete.source.contains("A: [0.8, 0.7]"));
    assert!(point_delete.source.contains("C: [0.4, 0.3]"));
    let out_of_range = apply_edit(
        quadrant,
        &Edit::Kind(KindEdit::Quadrant(QuadrantEdit::AddPoint {
            label: "Bad".into(),
            x: 1.5,
            y: 0.5,
        })),
    )
    .unwrap_err();
    assert_eq!(out_of_range.kind, ErrorKind::InvalidEdit);

    let xy =
        "xychart-beta\n  %% keep\n  title Sales\n  x-axis Q1, Q2\n  y-axis Units\n  bar [10, 20]\n";
    let xy_title = apply_kind(
        xy,
        KindEdit::XYChart(XYChartEdit::SetTitle {
            title: "Revenue".into(),
        }),
    );
    assert!(xy_title.source.contains("title Revenue"));
    let xlabel = apply_kind(
        &xy_title.source,
        KindEdit::XYChart(XYChartEdit::SetXAxisLabel {
            label: "Quarter".into(),
        }),
    );
    assert!(xlabel.source.contains("x-axis Quarter [Q1, Q2]"));
    let cats = apply_kind(
        &xlabel.source,
        KindEdit::XYChart(XYChartEdit::SetXAxisCategories {
            categories: vec!["Q1".into(), "Q2".into(), "Q3".into()],
        }),
    );
    assert!(cats.source.contains("[Q1, Q2, Q3]"));
    let yaxis = apply_kind(
        &cats.source,
        KindEdit::XYChart(XYChartEdit::SetYAxis {
            label: Some("Units".into()),
            min: Some(0.0),
            max: Some(100.0),
        }),
    );
    assert!(yaxis.source.contains("y-axis \"Units\" 0 --> 100"));
    let series = apply_kind(
        &yaxis.source,
        KindEdit::XYChart(XYChartEdit::AddSeries {
            kind: SeriesKind::Line,
            label: Some("Trend".into()),
            values: vec![1.0, 2.0, 3.0],
        }),
    );
    assert!(series.source.contains("line Trend [1, 2, 3]"));
    let series_edit = apply_kind(
        &series.source,
        KindEdit::XYChart(XYChartEdit::EditSeries {
            index: 1,
            kind: Some(SeriesKind::Bar),
            label: Some(Some("Bars".into())),
            values: Some(vec![4.0, 5.0, 6.0]),
        }),
    );
    assert!(
        series_edit.source.contains("bar Bars [ 4, 5, 6]")
            || series_edit.source.contains("bar Bars [4, 5, 6]")
    );
    let series_delete = apply_kind(
        &series_edit.source,
        KindEdit::XYChart(XYChartEdit::DeleteSeries { index: 0 }),
    );
    assert!(!series_delete.source.contains("bar [10, 20]"));
    assert!(series_delete.source.contains("%% keep"));
    let empty = apply_edit(
        xy,
        &Edit::Kind(KindEdit::XYChart(XYChartEdit::AddSeries {
            kind: SeriesKind::Bar,
            label: None,
            values: Vec::new(),
        })),
    )
    .unwrap_err();
    assert_eq!(empty.kind, ErrorKind::InvalidEdit);
}

#[test]
fn req_dgm_6_data_table_kinds_gantt_timeline_journey() {
    let gantt = "gantt\n  title Plan\n  dateFormat YYYY-MM-DD\n  section Build\n  Build: a1, 2020-01-01, 3d\n";
    let section = apply_kind(
        gantt,
        KindEdit::Gantt(GanttEdit::AddSection {
            name: "Test".into(),
        }),
    );
    let task = apply_kind(
        &section.source,
        KindEdit::Gantt(GanttEdit::AddTask {
            section: Some("Test".into()),
            label: "Verify".into(),
            id: Some("t1".into()),
            start: None,
            duration: Some("2d".into()),
            after: Some("a1".into()),
            status: Some(GanttStatus::Active),
        }),
    );
    assert!(task.source.contains("Verify : active, t1, 2d, after a1"));
    let edited = apply_kind(
        &task.source,
        KindEdit::Gantt(GanttEdit::EditTask {
            index: 1,
            label: Some("Checked".into()),
            id: Some(Some("t2".into())),
            start: None,
            duration: None,
            after: None,
            status: Some(Some(GanttStatus::Done)),
        }),
    );
    assert!(edited.source.contains("Checked : done, t2, 2d, after a1"));
    let refused_delete = apply_edit(
        &task.source,
        &Edit::Kind(KindEdit::Gantt(GanttEdit::DeleteTask {
            index: 0,
            only_if_not_referenced: true,
        })),
    )
    .unwrap_err();
    assert_eq!(refused_delete.kind, ErrorKind::InvalidEdit);
    let deleted = apply_kind(
        &task.source,
        KindEdit::Gantt(GanttEdit::DeleteTask {
            index: 1,
            only_if_not_referenced: true,
        }),
    );
    assert!(!deleted.source.contains("Verify"));
    let section_guard = apply_edit(
        &task.source,
        &Edit::Kind(KindEdit::Gantt(GanttEdit::DeleteSection {
            name: "Test".into(),
            if_empty: true,
        })),
    )
    .unwrap_err();
    assert_eq!(section_guard.kind, ErrorKind::InvalidEdit);
    let bad_after = apply_edit(
        gantt,
        &Edit::Kind(KindEdit::Gantt(GanttEdit::AddTask {
            section: None,
            label: "Broken".into(),
            id: Some("x".into()),
            start: None,
            duration: Some("1d".into()),
            after: Some("nope".into()),
            status: None,
        })),
    )
    .unwrap_err();
    assert_eq!(bad_after.kind, ErrorKind::InvalidEdit);

    let timeline =
        "timeline\n  title History\n  section Modern\n  2020 : Launch\n  : standalone line\n";
    let tl_section = apply_kind(
        timeline,
        KindEdit::Timeline(TimelineEdit::AddSection {
            name: "Future".into(),
        }),
    );
    let tl_period = apply_kind(
        &tl_section.source,
        KindEdit::Timeline(TimelineEdit::AddPeriod {
            time: "2030".into(),
            events: vec!["Moon".into(), "Mars".into()],
        }),
    );
    assert!(tl_period.source.contains("2030 : Moon : Mars"));
    let tl_time = apply_kind(
        &tl_period.source,
        KindEdit::Timeline(TimelineEdit::SetPeriodTime {
            index: 1,
            time: "2031".into(),
        }),
    );
    assert!(tl_time.source.contains("2031 : Moon : Mars"));
    let tl_event = apply_kind(
        &tl_time.source,
        KindEdit::Timeline(TimelineEdit::EditEvent {
            period: 1,
            event_index: 0,
            text: "Earth".into(),
        }),
    );
    assert!(tl_event.source.contains("2031 : Earth : Mars"));
    let tl_add_event = apply_kind(
        &tl_event.source,
        KindEdit::Timeline(TimelineEdit::AddEvent {
            period: 1,
            text: "Stars".into(),
        }),
    );
    assert!(tl_add_event.source.contains("Earth : Mars : Stars"));
    let tl_del_event = apply_kind(
        &tl_add_event.source,
        KindEdit::Timeline(TimelineEdit::DeleteEvent {
            period: 1,
            event_index: 2,
        }),
    );
    assert!(!tl_del_event.source.contains("Stars"));
    let tl_direction = check_round_trip(
        timeline,
        Edit::SetDirection {
            direction: Direction::TopDown,
        },
    );
    assert!(tl_direction.source.starts_with("timeline TD"));
    assert!(!tl_direction.source.contains("direction TD"));
    assert!(tl_direction.source.contains(": standalone line"));
    let colon = apply_edit(
        timeline,
        &Edit::Kind(KindEdit::Timeline(TimelineEdit::AddPeriod {
            time: "2025".into(),
            events: vec!["Bad: event".into()],
        })),
    )
    .unwrap_err();
    assert_eq!(colon.kind, ErrorKind::InvalidEdit);

    let journey = "journey\n  title Trip\n  section Day 1\n    Walk: 4: Me\n";
    let j_section = apply_kind(
        journey,
        KindEdit::Journey(JourneyEdit::AddSection {
            name: "Day 2".into(),
        }),
    );
    let j_task = apply_kind(
        &j_section.source,
        KindEdit::Journey(JourneyEdit::AddTask {
            section: Some("Day 2".into()),
            label: "Run".into(),
            score: 5.0,
            actors: vec!["You".into(), "Me".into()],
        }),
    );
    assert!(j_task.source.contains("Run: 5: You, Me"));
    let j_edit = apply_kind(
        &j_task.source,
        KindEdit::Journey(JourneyEdit::EditTask {
            index: 1,
            label: Some("Sprint".into()),
            score: Some(4.5),
            actors: Some(vec!["You".into()]),
        }),
    );
    assert!(j_edit.source.contains("Sprint: 4.5: You"));
    let j_bad_score = apply_edit(
        journey,
        &Edit::Kind(KindEdit::Journey(JourneyEdit::AddTask {
            section: None,
            label: "Bad".into(),
            score: 9.0,
            actors: Vec::new(),
        })),
    )
    .unwrap_err();
    assert_eq!(j_bad_score.kind, ErrorKind::InvalidEdit);
    let j_bad_actor = apply_edit(
        journey,
        &Edit::Kind(KindEdit::Journey(JourneyEdit::AddTask {
            section: None,
            label: "Bad".into(),
            score: 3.0,
            actors: vec!["a,b".into()],
        })),
    )
    .unwrap_err();
    assert_eq!(j_bad_actor.kind, ErrorKind::InvalidEdit);
    let j_delete = apply_kind(
        &j_edit.source,
        KindEdit::Journey(JourneyEdit::DeleteTask { index: 1 }),
    );
    assert!(!j_delete.source.contains("Sprint"));
    let j_set = apply_kind(
        &j_delete.source,
        KindEdit::Journey(JourneyEdit::DeleteSection {
            name: "Day 2".into(),
            if_empty: true,
        }),
    );
    assert!(!j_set.source.contains("section Day 2"));
}

#[test]
fn req_dgm_6_domain_kinds_sankey_packet_and_kanban() {
    let sankey = "sankey-beta\n  A, B, 10\n  B, C, 5\n";
    let added = apply_kind(
        sankey,
        KindEdit::Sankey(SankeyEdit::AddLink {
            from: "A".into(),
            to: "C".into(),
            value: 3.0,
        }),
    );
    assert!(added.source.contains("A, C, 3"));
    let value = apply_kind(
        &added.source,
        KindEdit::Sankey(SankeyEdit::SetLinkValue {
            index: 0,
            value: 12.0,
        }),
    );
    assert!(value.source.contains("A, B, 12"));
    let renamed = apply_kind(
        &value.source,
        KindEdit::Sankey(SankeyEdit::RenameNode {
            old: "B".into(),
            new: "Mid".into(),
        }),
    );
    assert!(renamed.source.contains("A, Mid, 12"));
    assert!(renamed.source.contains("Mid, C, 5"));
    let node_delete = apply_kind(
        &renamed.source,
        KindEdit::Sankey(SankeyEdit::DeleteNode { name: "Mid".into() }),
    );
    assert!(!node_delete.source.contains("Mid"));
    assert!(node_delete.source.contains("A, C, 3"));
    let cycle = apply_edit(
        sankey,
        &Edit::Kind(KindEdit::Sankey(SankeyEdit::AddLink {
            from: "C".into(),
            to: "A".into(),
            value: 1.0,
        })),
    )
    .unwrap_err();
    assert_eq!(cycle.kind, ErrorKind::InvalidEdit);
    let link_delete = apply_kind(
        sankey,
        KindEdit::Sankey(SankeyEdit::DeleteLink { index: 1 }),
    );
    assert!(!link_delete.source.contains("B, C, 5"));

    let packet = "packet\n  0-3: \"Version\"\n  4-7: \"IHL\"\n";
    let field = apply_kind(
        packet,
        KindEdit::Packet(PacketEdit::AddField {
            label: "Length".into(),
            width_bits: 8,
        }),
    );
    assert!(field.source.contains("8-15: \"Length\""));
    let width = apply_kind(
        &field.source,
        KindEdit::Packet(PacketEdit::SetFieldWidth { index: 1, bits: 8 }),
    );
    assert!(width.source.contains("4-11: \"IHL\""));
    assert!(width.source.contains("12-19: \"Length\""));
    let field_delete = apply_kind(
        &width.source,
        KindEdit::Packet(PacketEdit::DeleteField { index: 0 }),
    );
    assert!(!field_delete.source.contains("Version"));
    assert!(field_delete.source.contains("0-7: \"IHL\""));
    assert!(field_delete.source.contains("8-15: \"Length\""));
    let label = apply_kind(
        packet,
        KindEdit::Packet(PacketEdit::SetFieldLabel {
            index: 0,
            label: "Ver".into(),
        }),
    );
    assert!(label.source.contains("\"Ver\""));
    let bad_width = apply_edit(
        packet,
        &Edit::Kind(KindEdit::Packet(PacketEdit::SetFieldWidth {
            index: 0,
            bits: 0,
        })),
    )
    .unwrap_err();
    assert_eq!(bad_width.kind, ErrorKind::InvalidEdit);

    let kanban = "kanban\n  todo[To Do]\n    t1[Task]\n    t2[Other]\n      ::icon(fa fa-book)\n  done[Done]\n    t3[Merged]\n";
    let column = apply_kind(
        kanban,
        KindEdit::Kanban(KanbanEdit::AddColumn {
            id: "doing".into(),
            label: Some("Doing".into()),
        }),
    );
    assert!(column.source.contains("doing[Doing]"));
    let card = apply_kind(
        &column.source,
        KindEdit::Kanban(KanbanEdit::AddCard {
            column: "doing".into(),
            id: "t4".into(),
            label: "New card".into(),
            meta: Some("assigned: alice".into()),
        }),
    );
    assert!(card.source.contains("t4[New card] @{ assigned: alice }"));
    let card_edit = apply_kind(
        &card.source,
        KindEdit::Kanban(KanbanEdit::EditCard {
            key: "t4".into(),
            id: None,
            label: Some("Renamed".into()),
            meta: Some(Some("assigned: bob".into())),
        }),
    );
    assert!(card_edit.source.contains("t4[Renamed] @{ assigned: bob }"));
    let moved = apply_kind(
        kanban,
        KindEdit::Kanban(KanbanEdit::MoveCard {
            key: "t2".into(),
            to_column: "done".into(),
            before: Some("t3".into()),
            after: None,
        }),
    );
    let moved_diagram = parse(&moved.source).unwrap();
    let DiagramDetails::Kanban(view) = moved_diagram.details() else {
        panic!("kanban view");
    };
    let done_key = view
        .columns
        .iter()
        .find(|column| column.id == "done")
        .expect("done column")
        .key
        .clone();
    let t2 = view.cards.iter().find(|card| card.id == "t2").unwrap();
    assert_eq!(t2.column, done_key);
    assert!(t2.decorations.iter().any(|d| d.contains("::icon")));
    let card_delete = apply_kind(
        kanban,
        KindEdit::Kanban(KanbanEdit::DeleteCard { key: "t2".into() }),
    );
    assert!(!card_delete.source.contains("t2"));
    assert!(!card_delete.source.contains("::icon(fa fa-book)"));
    let column_delete = apply_kind(
        kanban,
        KindEdit::Kanban(KanbanEdit::DeleteColumn {
            key: "todo".into(),
            cascade: true,
        }),
    );
    assert!(!column_delete.source.contains("todo[To Do]"));
    assert!(column_delete.source.contains("done[Done]"));
    let refused_column = apply_edit(
        kanban,
        &Edit::Kind(KindEdit::Kanban(KanbanEdit::DeleteColumn {
            key: "todo".into(),
            cascade: false,
        })),
    )
    .unwrap_err();
    assert_eq!(refused_column.kind, ErrorKind::InvalidEdit);
    let bad_meta = apply_edit(
        kanban,
        &Edit::Kind(KindEdit::Kanban(KanbanEdit::EditCard {
            key: "t1".into(),
            id: None,
            label: None,
            meta: Some(Some("{unbalanced".into())),
        })),
    )
    .unwrap_err();
    assert_eq!(bad_meta.kind, ErrorKind::InvalidEdit);
}

#[test]
fn req_dgm_6_domain_kinds_architecture_gitgraph_and_treemap() {
    let architecture = "architecture-beta\n  %% keep\n  group cloud(cloud)[Cloud]\n  service web(server)[Web] in cloud\n  service db(database)[DB] in cloud\n  web:R --> L:db\n";
    let junction = apply_kind(
        architecture,
        KindEdit::Architecture(ArchitectureEdit::AddJunction {
            id: "j1".into(),
            parent: Some("cloud".into()),
        }),
    );
    assert!(junction.source.contains("junction j1 in cloud"));
    let service = apply_kind(
        &junction.source,
        KindEdit::Architecture(ArchitectureEdit::AddService {
            id: "api".into(),
            label: Some("API".into()),
            icon: Some("server".into()),
            parent: Some("cloud".into()),
        }),
    );
    assert!(service.source.contains("service api(server)[API] in cloud"));
    let edge = apply_kind(
        &service.source,
        KindEdit::Architecture(ArchitectureEdit::AddEdge {
            from: "web".into(),
            to: "api".into(),
            from_port: Some(ArchPort::Bottom),
            to_port: Some(ArchPort::Left),
            arrow_start: false,
            arrow_end: true,
        }),
    );
    assert!(edge.source.contains("web:B --> L:api"));
    let ports = apply_kind(
        &edge.source,
        KindEdit::Architecture(ArchitectureEdit::SetEdgePorts {
            index: 1,
            from_port: Some(ArchPort::Top),
            to_port: Some(ArchPort::Right),
        }),
    );
    assert!(ports.source.contains("web:T --> R:api"));
    let arrows = apply_kind(
        &ports.source,
        KindEdit::Architecture(ArchitectureEdit::SetEdgeArrows {
            index: 1,
            arrow_start: true,
            arrow_end: false,
        }),
    );
    assert!(arrows.source.contains("web:T <-- R:api"));
    let renamed = apply_kind(
        architecture,
        KindEdit::Architecture(ArchitectureEdit::RenameElement {
            id: "web".into(),
            label: "Frontend".into(),
        }),
    );
    assert!(
        renamed
            .source
            .contains("service web(server)[Frontend] in cloud")
    );
    let parent = apply_kind(
        architecture,
        KindEdit::Architecture(ArchitectureEdit::SetParent {
            id: "db".into(),
            parent: None,
        }),
    );
    assert!(
        parent.source.contains("service db(database)[DB]\n")
            || parent.source.contains("service db(database)[DB] ")
    );
    let deleted = apply_kind(
        architecture,
        KindEdit::Architecture(ArchitectureEdit::DeleteElement {
            id: "web".into(),
            cascade: false,
        }),
    );
    assert!(!deleted.source.contains("service web"));
    assert!(!deleted.source.contains("-->"));
    assert!(deleted.source.contains("service db"));
    let cycle = apply_edit(
        architecture,
        &Edit::Kind(KindEdit::Architecture(ArchitectureEdit::SetParent {
            id: "cloud".into(),
            parent: Some("cloud".into()),
        })),
    )
    .unwrap_err();
    assert_eq!(cycle.kind, ErrorKind::InvalidEdit);
    let bad_port = apply_edit(
        architecture,
        &Edit::Kind(KindEdit::Architecture(ArchitectureEdit::AddEdge {
            from: "web".into(),
            to: "db".into(),
            from_port: Some(ArchPort::Left),
            to_port: None,
            arrow_start: false,
            arrow_end: true,
        })),
    );
    assert!(bad_port.is_ok(), "valid ports work");

    let gitgraph = "gitGraph\n  commit id:\"a\" msg:\"root\"\n";
    let branch = apply_kind(
        gitgraph,
        KindEdit::GitGraph(GitGraphEdit::AddBranch {
            name: "feature".into(),
            order: None,
        }),
    );
    assert!(branch.source.contains("branch feature"));
    let commit_other = apply_kind(
        &branch.source,
        KindEdit::GitGraph(GitGraphEdit::AddCommit {
            branch: Some("main".into()),
            id: Some("b".into()),
            message: Some("on main".into()),
            tags: vec!["v1".into()],
            commit_type: Some(GitCommitType::Highlight),
        }),
    );
    assert!(commit_other.source.contains("checkout main"));
    assert!(commit_other.source.contains("checkout feature"));
    let commit_view = parse(&commit_other.source).unwrap();
    let DiagramDetails::GitGraph(cg) = commit_view.details() else {
        panic!("gitgraph view");
    };
    assert_eq!(cg.active_branch, "feature");
    assert_eq!(cg.commits[1].branch, "main");
    let edited = apply_kind(
        &commit_other.source,
        KindEdit::GitGraph(GitGraphEdit::EditCommit {
            commit_index: 0,
            message: Some(Some("renamed root".into())),
            id: Some(Some("a".into())),
            tags: Some(vec!["base".into()]),
            commit_type: Some(GitCommitType::Reverse),
        }),
    );
    assert!(edited.source.contains("msg:\"renamed root\""));
    assert!(edited.source.contains("tag:\"base\""));
    assert!(edited.source.contains("type:REVERSE"));
    let checkout = apply_kind(
        &branch.source,
        KindEdit::GitGraph(GitGraphEdit::Checkout {
            name: "main".into(),
        }),
    );
    assert!(checkout.source.contains("checkout main"));
    let merge = apply_kind(
        &branch.source,
        KindEdit::GitGraph(GitGraphEdit::AddMerge {
            from_branch: "main".into(),
            id: Some("m".into()),
            tags: vec!["merged".into()],
            commit_type: None,
        }),
    );
    assert!(merge.source.contains("merge main"));
    let commit_delete = apply_kind(
        gitgraph,
        KindEdit::GitGraph(GitGraphEdit::DeleteCommit { commit_index: 0 }),
    );
    assert!(!commit_delete.source.contains("commit"));
    let direction = apply_kind(
        gitgraph,
        KindEdit::GitGraph(GitGraphEdit::SetDirection {
            direction: Direction::TopDown,
        }),
    );
    assert!(direction.source.contains("direction TD"));
    let order_refused = apply_edit(
        gitgraph,
        &Edit::Kind(KindEdit::GitGraph(GitGraphEdit::AddBranch {
            name: "ordered".into(),
            order: Some(2.0),
        })),
    )
    .unwrap_err();
    assert_eq!(order_refused.kind, ErrorKind::Unsupported);

    let treemap = "treemap-beta\n  title Chart\n  %% keep\n  Root: 100\n    Child: 60\n";
    let section = apply_kind(
        treemap,
        KindEdit::Treemap(TreemapEdit::AddSection {
            parent: Some("Root".into()),
            label: "Branch".into(),
        }),
    );
    assert!(section.source.contains("    Branch"));
    assert!(section.source.contains("title Chart"));
    let leaf = apply_kind(
        &section.source,
        KindEdit::Treemap(TreemapEdit::AddLeaf {
            parent: Some("Branch".into()),
            label: "Leaf".into(),
            value: 25.0,
        }),
    );
    assert!(leaf.source.contains("      Leaf: 25"));
    let renamed = apply_kind(
        &leaf.source,
        KindEdit::Treemap(TreemapEdit::RenameNode {
            key: "Root".into(),
            label: "Top".into(),
        }),
    );
    assert!(renamed.source.contains("Top: 100"));
    let valued = apply_kind(
        &renamed.source,
        KindEdit::Treemap(TreemapEdit::SetLeafValue {
            key: "Child".into(),
            value: 80.0,
        }),
    );
    assert!(valued.source.contains("Child: 80"));
    let subtree = apply_kind(
        &leaf.source,
        KindEdit::Treemap(TreemapEdit::DeleteNode {
            key: "Branch".into(),
            cascade: true,
        }),
    );
    assert!(subtree.source.contains("Root: 100"));
    assert!(!subtree.source.contains("Branch"));
    assert!(!subtree.source.contains("Leaf"));
    assert!(subtree.source.contains("title Chart"));
    let bad_value = apply_edit(
        treemap,
        &Edit::Kind(KindEdit::Treemap(TreemapEdit::AddLeaf {
            parent: None,
            label: "Bad".into(),
            value: -3.0,
        })),
    )
    .unwrap_err();
    assert_eq!(bad_value.kind, ErrorKind::InvalidEdit);
}

#[test]
fn req_dgm_6_radar_zenuml_and_source_only_kinds() {
    let radar =
        "radar-beta\n  title Radar\n  showLegend\n  axis Speed, Quality\n  curve Alpha {3, 4}\n";
    let curve = apply_kind(
        radar,
        KindEdit::Radar(RadarEdit::AddCurve {
            name: "Beta".into(),
            values: vec![5.0, 2.0],
        }),
    );
    assert!(curve.source.contains("curve Beta {5, 2}"));
    let edit_curve = apply_kind(
        &curve.source,
        KindEdit::Radar(RadarEdit::EditCurve {
            index: 0,
            name: Some("Alpha2".into()),
            values: Some(vec![1.0, 2.0]),
        }),
    );
    assert!(edit_curve.source.contains("curve Alpha2 { 1, 2}"));
    let rename_axis = apply_kind(
        &curve.source,
        KindEdit::Radar(RadarEdit::RenameAxis {
            index: 0,
            name: "Velocity".into(),
        }),
    );
    assert!(rename_axis.source.contains("axis Velocity, Quality"));
    let add_axis_refused = apply_edit(
        &curve.source,
        &Edit::Kind(KindEdit::Radar(RadarEdit::AddAxis {
            name: "Range".into(),
        })),
    )
    .unwrap_err();
    assert_eq!(add_axis_refused.kind, ErrorKind::InvalidEdit);
    let delete_axis_refused = apply_edit(
        radar,
        &Edit::Kind(KindEdit::Radar(RadarEdit::DeleteAxis { index: 0 })),
    )
    .unwrap_err();
    assert_eq!(delete_axis_refused.kind, ErrorKind::InvalidEdit);
    let no_curve_axis = "radar-beta\n  axis Speed, Quality\n";
    let axis_added = apply_kind(
        no_curve_axis,
        KindEdit::Radar(RadarEdit::AddAxis {
            name: "Range".into(),
        }),
    );
    assert!(axis_added.source.contains("axis Speed, Quality, Range"));
    let axis_deleted = apply_kind(
        no_curve_axis,
        KindEdit::Radar(RadarEdit::DeleteAxis { index: 0 }),
    );
    assert!(axis_deleted.source.contains("axis Quality"));
    let negative = apply_edit(
        radar,
        &Edit::Kind(KindEdit::Radar(RadarEdit::AddCurve {
            name: "Bad".into(),
            values: vec![-1.0, 2.0],
        })),
    )
    .unwrap_err();
    assert_eq!(negative.kind, ErrorKind::InvalidEdit);
    assert!(edit_curve.source.contains("title Radar"));
    assert!(edit_curve.source.contains("showLegend"));

    let zen = "zenuml\n  title Flow\n  Alice->Bob: Hi\n  Bob->Alice: Hey\n";
    let added = apply_kind(
        zen,
        KindEdit::ZenUml(ZenUmlEdit::AddMessage {
            from: "Bob".into(),
            to: "Carol".into(),
            label: Some("Ping".into()),
            style: MessageStyle::DottedArrow,
        }),
    );
    assert!(added.source.contains("Bob-->>Carol: Ping"));
    let edited = apply_kind(
        &added.source,
        KindEdit::ZenUml(ZenUmlEdit::SetMessageLabel {
            index: 0,
            label: Some("Hello".into()),
        }),
    );
    assert!(edited.source.contains("Alice->Bob: Hello"));
    let styled = apply_kind(
        &edited.source,
        KindEdit::ZenUml(ZenUmlEdit::SetMessageStyle {
            index: 0,
            style: MessageStyle::DottedLine,
        }),
    );
    assert!(styled.source.contains("Alice-->Bob: Hello"));
    let moved = apply_kind(
        zen,
        KindEdit::ZenUml(ZenUmlEdit::MoveMessage {
            index: 1,
            before: Some(0),
            after: None,
        }),
    );
    assert!(moved.source.find("Bob->Alice").unwrap() < moved.source.find("Alice->Bob").unwrap());
    let deleted = apply_kind(
        zen,
        KindEdit::ZenUml(ZenUmlEdit::DeleteMessage { index: 1 }),
    );
    assert!(!deleted.source.contains("Hey"));
    assert!(deleted.source.contains("Alice->Bob: Hi"));
    let advanced = "zenuml\n  if (x) {\n    Alice->Bob: Hi\n  }\n";
    let refused = apply_edit(
        advanced,
        &Edit::Kind(KindEdit::ZenUml(ZenUmlEdit::AddMessage {
            from: "A".into(),
            to: "B".into(),
            label: None,
            style: MessageStyle::SolidArrow,
        })),
    )
    .unwrap_err();
    assert_eq!(refused.kind, ErrorKind::Unsupported);
    let preserved = apply_kind(
        advanced,
        KindEdit::ZenUml(ZenUmlEdit::SetMessageLabel {
            index: 0,
            label: Some("Changed".into()),
        }),
    );
    assert!(preserved.source.contains("if (x) {"));
    assert!(preserved.source.contains("Changed"));
    let newline = apply_edit(
        zen,
        &Edit::Kind(KindEdit::ZenUml(ZenUmlEdit::SetMessageLabel {
            index: 0,
            label: Some("bad\nlabel".into()),
        })),
    )
    .unwrap_err();
    assert_eq!(newline.kind, ErrorKind::InvalidEdit);

    let c4 = apply_edit(
        corpus_source(DiagramKind::C4),
        &Edit::Kind(KindEdit::C4(C4Edit::SourceOnly)),
    )
    .unwrap_err();
    assert_eq!(c4.kind, ErrorKind::Unsupported);
    let block = apply_edit(
        corpus_source(DiagramKind::Block),
        &Edit::Kind(KindEdit::Block(BlockEdit::SourceOnly)),
    )
    .unwrap_err();
    assert_eq!(block.kind, ErrorKind::Unsupported);
}

#[test]
fn req_dgm_6_hostile_and_truncated_sources_never_panic() {
    let alphabet: Vec<char> = "abcXYZ0123 []{}()|\"'-=>.:;%%/+@#,\n\té中\u{1f600}"
        .chars()
        .collect();
    let mut rng = Lcg::new(0x5EED);
    let mut inputs = vec![
        String::new(),
        "pie\n  \": 1\n".into(),
        "sankey-beta\n  \", \", 1\n".into(),
    ];
    for kind in ALL_KINDS {
        let corpus = corpus_source(kind);
        inputs.push(corpus.to_string());
        for cut in (0..corpus.len().min(90)).step_by(3) {
            if corpus.is_char_boundary(cut) {
                inputs.push(corpus[..cut].to_string());
            }
        }
    }
    for _ in 0..80 {
        let len = rng.next_below(160);
        let mut text = String::new();
        for _ in 0..len {
            text.push(alphabet[rng.next_below(alphabet.len())]);
        }
        inputs.push(text);
    }
    for (index, source) in inputs.iter().enumerate() {
        assert!(
            catch_unwind(AssertUnwindSafe(|| {
                if let Ok(diagram) = parse(source) {
                    let _ = diagram.details().items();
                    for item in diagram.details().items().iter().take(4) {
                        let _ = diagram.selection_form(&item.key);
                    }
                    let _ = diagram.default_add_edit(None);
                    let _ = diagram.default_add_relation_edit(None);
                    if let Some(key) = diagram.details().items().first().map(|i| i.key.clone()) {
                        let _ = diagram.default_delete_edit(&key);
                    }
                }
            }))
            .is_ok(),
            "hostile input {index} panicked in view/forms: {source:?}"
        );
        for edit in [
            Edit::AddNode {
                id: "Z".into(),
                label: "Z".into(),
                shape: NodeShape::Rectangle,
            },
            Edit::DeleteNode { id: "A".into() },
            Edit::RenameNode {
                id: "A".into(),
                label: "B".into(),
            },
            Edit::SetNodeShape {
                id: "A".into(),
                shape: NodeShape::Diamond,
            },
            Edit::AddEdge {
                from: "A".into(),
                to: "B".into(),
                label: None,
            },
            Edit::SetDirection {
                direction: Direction::LeftRight,
            },
            Edit::SetTitle { title: "T".into() },
        ] {
            assert!(
                catch_unwind(AssertUnwindSafe(|| apply_edit(source, &edit))).is_ok(),
                "hostile input {index} panicked in apply_edit {edit:?}"
            );
        }
    }
}

struct Lcg(u64);
impl Lcg {
    fn new(seed: u64) -> Self {
        Self(seed)
    }
    fn next_u64(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        self.0
    }
    fn next_below(&mut self, n: usize) -> usize {
        (self.next_u64() >> 33) as usize % n.max(1)
    }
}

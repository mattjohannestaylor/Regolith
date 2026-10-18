//! F7: a fixed accessibility walkthrough with expected announcements (section 5.12, E6, AC-ED-8).
//!
//! Two kinds of expectation are recorded for each step. `expected_tree` is what the accessibility
//! tree must contain; a headless test can check it where the toolkit allows (REQ-ED-8). The
//! `expected_announcement` is what a screen reader should say; it is checked by hand with Orca on
//! Fedora and NVDA in the Windows VM, and the real wording is recorded next to it.
//!
//! `[A]` Every expectation follows D16, the default for concealed syntax: rendered text for lines the
//! caret is not on, source text for the active line. They are assumptions until validated with
//! screen-reader users.

/// The note the walkthrough runs on.
pub const F7_DOCUMENT: &str = "# Walkthrough\n\
\n\
A **bold** word and a [[Target|link text]] here.\n\
\n\
- [ ] Buy milk\n\
\n\
| Name | Qty |\n\
|---|---|\n\
| Tea | 2 |\n\
\n\
![[photo.png|300]]\n";

/// One step of the walkthrough.
#[derive(Clone, Copy, Debug)]
pub struct Step {
    /// Stable identifier.
    pub id: &'static str,
    /// What the step checks, in a few words.
    pub title: &'static str,
    /// What the tester (or the scripted driver) does. Lines are 1-based.
    pub action: &'static str,
    /// What a screen reader should announce `[A]`.
    pub expected_announcement: &'static str,
    /// What the accessibility tree must expose.
    pub expected_tree: &'static str,
}

/// The walkthrough, in order.
pub const F7_STEPS: &[Step] = &[
    Step {
        id: "F7-01",
        title: "Heading, caret on the line",
        action: "Place the caret on line 1 and read the line.",
        expected_announcement: "heading level 1, # Walkthrough",
        expected_tree: "role=heading level=1; text=\"# Walkthrough\" (active line, source); caret=0",
    },
    Step {
        id: "F7-02",
        title: "Concealed line, caret elsewhere",
        action: "With the caret on line 1, move the screen reader's review cursor to line 3 and read it.",
        expected_announcement: "A bold word and a link text here. (the word \"link text\" is spoken as a link)",
        expected_tree: "role=paragraph; text=\"A bold word and a link text here.\" (rendered); child role=link name=\"link text\"",
    },
    Step {
        id: "F7-03",
        title: "Active line shows source",
        action: "Move the caret to line 3 and read the line.",
        expected_announcement: "A **bold** word and a [[Target|link text]] here.",
        expected_tree: "text=\"A **bold** word and a [[Target|link text]] here.\" (active line, source)",
    },
    Step {
        id: "F7-04",
        title: "By character across markers",
        action: "On line 3, with the caret before \"A\", press Right six times.",
        expected_announcement: "A, space, star, star, b, o",
        expected_tree: "caret offsets 0 to 6 in line 3; each step reports the character it passed",
    },
    Step {
        id: "F7-05",
        title: "By word across a marked word",
        action: "On line 3, with the caret at the start, press Ctrl+Right three times.",
        expected_announcement: "A, **bold**, word",
        expected_tree: "caret at the start of each word; marker characters belong to the word they touch",
    },
    Step {
        id: "F7-06",
        title: "Selection across a link",
        action: "On line 3, select from before \"[[\" to after \"]]\" with Shift+Right.",
        expected_announcement: "selected: [[Target|link text]]",
        expected_tree: "selection covers exactly the bytes of \"[[Target|link text]]\"; anchor and focus in line 3",
    },
    Step {
        id: "F7-07",
        title: "Leaving a line conceals it again",
        action: "Move the caret from line 3 to line 1.",
        expected_announcement: "heading level 1, # Walkthrough",
        expected_tree: "line 3 text returns to its rendered form; the caret is reported on line 1",
    },
    Step {
        id: "F7-08",
        title: "Task checkbox",
        action: "Move to line 5. Press Space to toggle the box.",
        expected_announcement: "check box, not checked, Buy milk; after Space: checked",
        expected_tree: "role=checkbox name=\"Buy milk\" checked=false then true; the document line changed from \"- [ ]\" to \"- [x]\" and no other byte changed",
    },
    Step {
        id: "F7-09",
        title: "Table cell",
        action: "Move into the table, to the cell \"Tea\", then press Tab.",
        expected_announcement: "table, 2 columns, 2 rows; row 2, column 1, Tea; then row 2, column 2, 2",
        expected_tree: "role=table rows=2 columns=2; focused cell role=cell row=2 column=1 text=\"Tea\", then column=2 text=\"2\"",
    },
    Step {
        id: "F7-10",
        title: "Image",
        action: "Move to the image on line 11, then press Enter to reveal its source.",
        expected_announcement: "image, photo.png; after Enter: ![[photo.png|300]]",
        expected_tree: "role=image name=\"photo.png\"; after Enter the line is exposed as source text \"![[photo.png|300]]\"",
    },
];

/// The walkthrough as markdown, for a manual-test checklist and for digests.
pub fn walkthrough_text() -> String {
    let mut s = String::from("# F7 accessibility walkthrough\n\nDocument:\n\n```markdown\n");
    s.push_str(F7_DOCUMENT);
    s.push_str("```\n\n");
    for step in F7_STEPS {
        s.push_str(&format!("## {} {}\n\n", step.id, step.title));
        s.push_str(&format!("- Action: {}\n", step.action));
        s.push_str(&format!(
            "- Expected announcement [A]: {}\n",
            step.expected_announcement
        ));
        s.push_str(&format!("- Expected tree: {}\n", step.expected_tree));
        s.push_str("- Orca result: \n- NVDA result: \n\n");
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn step_ids_are_sequential_and_every_field_is_filled() {
        for (i, step) in F7_STEPS.iter().enumerate() {
            assert_eq!(step.id, format!("F7-{:02}", i + 1));
            assert!(!step.title.is_empty());
            assert!(!step.action.is_empty());
            assert!(!step.expected_announcement.is_empty());
            assert!(!step.expected_tree.is_empty());
        }
    }

    #[test]
    fn the_document_has_every_construct_the_steps_refer_to() {
        let lines: Vec<&str> = F7_DOCUMENT.lines().collect();
        assert_eq!(lines[0], "# Walkthrough");
        assert_eq!(lines[2], "A **bold** word and a [[Target|link text]] here.");
        assert_eq!(lines[4], "- [ ] Buy milk");
        assert_eq!(lines[6], "| Name | Qty |");
        assert_eq!(lines[8], "| Tea | 2 |");
        assert_eq!(lines[10], "![[photo.png|300]]");
        assert!(F7_DOCUMENT.ends_with('\n'));
    }

    #[test]
    fn the_steps_cover_the_scenarios_named_in_the_specification() {
        // 5.12 F7: read a concealed line by character, word and line; select across a link; focus a
        // task checkbox, a table cell and an image.
        let all: String = F7_STEPS
            .iter()
            .map(|s| format!("{} {}", s.title, s.action))
            .collect::<Vec<String>>()
            .join("\n");
        for needle in [
            "review cursor",
            "Right six times",
            "Ctrl+Right",
            "select from",
            "checkbox",
            "Tab",
            "image",
        ] {
            assert!(all.contains(needle), "no step mentions {needle:?}");
        }
    }

    #[test]
    fn walkthrough_text_lists_every_step() {
        let t = walkthrough_text();
        for step in F7_STEPS {
            assert!(t.contains(step.id));
        }
    }
}

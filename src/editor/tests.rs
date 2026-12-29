//! Tests for the editing commands. `|` in a string marks a cursor; `[` and
//! `]` mark a selection (anchor at `[`, head at `]`).

use super::selection::Motion;
use super::*;

/// Build an editor from marked text.
fn ed(marked: &str) -> EditorCore {
    ed_with(marked, Config::default())
}

fn ed_with(marked: &str, config: Config) -> EditorCore {
    let mut text = String::new();
    let mut sels = Vec::new();
    let mut anchor = None;
    let mut n = 0;
    for ch in marked.chars() {
        match ch {
            '|' => sels.push(Selection::cursor(n)),
            '[' => anchor = Some(n),
            ']' => sels.push(Selection {
                anchor: anchor.take().expect("[ before ]"),
                ..Selection::cursor(n)
            }),
            c => {
                text.push(c);
                n += 1;
            }
        }
    }
    let mut e = EditorCore::new(&text, config);
    if !sels.is_empty() {
        e.selections = sels;
    }
    e
}

/// The text with cursors and selections marked.
fn show(e: &EditorCore) -> String {
    let text: Vec<char> = e.text().chars().collect();
    let mut out = String::new();
    for i in 0..=text.len() {
        for s in &e.selections {
            if s.is_empty() && s.head == i {
                out.push('|');
            } else if !s.is_empty() && s.anchor == i {
                out.push('[');
            } else if !s.is_empty() && s.head == i {
                out.push(']');
            }
        }
        if i < text.len() {
            out.push(text[i]);
        }
    }
    out
}

fn spaces() -> Config {
    Config {
        tab_width: 4,
        insert_spaces: true,
    }
}

#[test]
fn typing_inserts_and_replaces_selection() {
    let mut e = ed("ab|c");
    e.insert("X");
    assert_eq!(show(&e), "abX|c");
    let mut e = ed("a[bc]d");
    e.insert("Z");
    assert_eq!(show(&e), "aZ|d");
}

#[test]
fn typing_at_several_cursors() {
    let mut e = ed("|a\n|b\n|c");
    e.insert("- ");
    assert_eq!(show(&e), "- |a\n- |b\n- |c");
}

#[test]
fn backspace_and_delete() {
    let mut e = ed("ab|c");
    e.backspace();
    assert_eq!(show(&e), "a|c");
    e.delete();
    assert_eq!(show(&e), "a|");
    let mut e = ed("|abc");
    e.backspace();
    assert_eq!(show(&e), "|abc", "nothing before the start");
    let mut e = ed("a\r\n|b");
    e.backspace();
    assert_eq!(show(&e), "a|b", "CRLF goes in one step");
}

#[test]
fn backspace_in_leading_spaces_goes_to_previous_tab_stop() {
    let mut e = ed_with("      |x", spaces());
    e.backspace();
    assert_eq!(show(&e), "    |x");
    e.backspace();
    assert_eq!(show(&e), "|x");
}

#[test]
fn word_and_line_deletes() {
    let mut e = ed("foo bar|");
    e.delete_word_back();
    assert_eq!(show(&e), "foo |");
    let mut e = ed("a\n  hello|");
    e.delete_to_line_start();
    assert_eq!(show(&e), "a\n|");
    e.delete_to_line_start();
    assert_eq!(show(&e), "a|", "at line start, joins with the line above");
}

#[test]
fn newline_keeps_indent() {
    let mut e = ed("\tx := 1|");
    e.newline();
    assert_eq!(show(&e), "\tx := 1\n\t|");
}

#[test]
fn newline_after_brace_indents_and_splits_the_pair() {
    let mut e = ed("func main() {|}");
    e.newline();
    assert_eq!(show(&e), "func main() {\n\t|\n}");
    let mut e = ed_with("if x {|", spaces());
    e.newline();
    assert_eq!(show(&e), "if x {\n    |");
}

#[test]
fn tab_inserts_tab_or_spaces_to_next_stop() {
    let mut e = ed("|x");
    e.tab();
    assert_eq!(show(&e), "\t|x");
    let mut e = ed_with("ab|x", spaces());
    e.tab();
    assert_eq!(show(&e), "ab  |x");
}

#[test]
fn tab_and_shift_tab_on_a_multi_line_selection() {
    let mut e = ed("[a\nb\n\nc]");
    e.tab();
    assert_eq!(e.text(), "\ta\n\tb\n\n\tc", "blank line left alone");
    e.outdent();
    assert_eq!(e.text(), "a\nb\n\nc");
}

#[test]
fn outdent_removes_one_level_and_keeps_cursor_on_text() {
    let mut e = ed_with("      fo|o", spaces());
    e.outdent();
    assert_eq!(show(&e), "  fo|o");
    let mut e = ed_with("  |  x", spaces());
    e.outdent();
    assert_eq!(
        show(&e),
        "|x",
        "cursor inside removed indent goes to line start"
    );
}

#[test]
fn undo_redo_round_trip() {
    let mut e = ed("hello|");
    e.insert(" ");
    e.insert("w");
    e.newline();
    e.paste("pasted");
    let after = show(&e);
    e.undo();
    e.undo();
    e.undo();
    assert_eq!(show(&e), "hello|");
    e.redo();
    e.redo();
    e.redo();
    assert_eq!(show(&e), after);
}

#[test]
fn typing_a_word_is_one_undo_step() {
    let mut e = ed("|");
    for c in "let".chars() {
        e.insert(&c.to_string());
    }
    e.insert(" ");
    for c in "x".chars() {
        e.insert(&c.to_string());
    }
    e.undo();
    assert_eq!(show(&e), "let|", "space started a new step");
    e.undo();
    assert_eq!(show(&e), "|");
}

#[test]
fn moving_the_cursor_ends_the_undo_step() {
    let mut e = ed("|ab");
    e.insert("x");
    e.move_cursors(Motion::Right, false);
    e.insert("y");
    e.undo();
    assert_eq!(e.text(), "xab");
}

#[test]
fn undo_with_several_cursors() {
    let mut e = ed("|a |b |c");
    e.insert("1");
    e.insert("2");
    assert_eq!(e.text(), "12a 12b 12c");
    e.undo();
    assert_eq!(show(&e), "|a |b |c");
}

#[test]
fn dirty_follows_undo_back_to_the_save() {
    let mut e = ed("x|");
    assert!(!e.is_dirty());
    e.insert("y");
    assert!(e.is_dirty());
    e.mark_saved();
    assert!(!e.is_dirty());
    e.insert("z");
    assert!(e.is_dirty());
    e.undo();
    assert!(!e.is_dirty(), "back at the saved text");
    e.undo();
    assert!(e.is_dirty(), "before the save");
}

#[test]
fn copy_cut_paste() {
    let e = ed("a[bc]d");
    assert_eq!(e.copy(), "bc");
    let e = ed("one\nt|wo\nthree");
    assert_eq!(e.copy(), "two\n", "no selection copies the line");
    let mut e = ed("one\nt|wo\nthree");
    assert_eq!(e.cut(), "two\n");
    assert_eq!(e.text(), "one\nthree");
    let mut e = ed("|x\n|y");
    e.paste("1\n2");
    assert_eq!(e.text(), "1x\n2y", "one clipboard line per cursor");
}

#[test]
fn overlapping_cursors_merge() {
    let mut e = ed("ab|c|");
    e.move_cursors(Motion::LineEnd, false);
    assert_eq!(e.selections.len(), 1);
}

#[test]
fn set_text_keeps_cursor_line_and_clears_undo() {
    let mut e = ed("a\nb|c\n");
    e.insert("x");
    e.set_text("A\nBC\nD");
    assert_eq!(e.cursor_line_col(), (1, 2));
    assert!(!e.is_dirty());
    assert!(!e.history.can_undo());
}

fn visual_rows(e: &EditorCore) -> Vec<(usize, String)> {
    (0..e.layout.len(&e.buffer))
        .map(|i| {
            let row = e.layout.row(&e.buffer, i);
            (row.line, e.buffer.slice(row.chars))
        })
        .collect()
}

#[test]
fn soft_wrap_prefers_spaces_and_splits_long_words_without_editing() {
    let text = "one two three\r\n\r\nabcdefghi\n";
    let mut e = ed(text);
    e.reflow(Some(7));
    assert_eq!(
        visual_rows(&e),
        [
            (0, "one ".into()),
            (0, "two ".into()),
            (0, "three".into()),
            (1, "".into()),
            (2, "abcdefg".into()),
            (2, "hi".into()),
            (3, "".into()),
        ]
    );
    e.reflow(Some(13));
    assert_eq!(e.layout.len(&e.buffer), 4);
    e.reflow(None);
    assert_eq!(e.text(), text);
    assert!(!e.is_dirty());
    assert!(!e.history.can_undo());
}

#[test]
fn hit_testing_preserves_both_sides_of_each_wrap() {
    let mut e = ed("hello world abcde\txy\t中🙂é\r\n\n\t\tending");
    for width in 1..=25 {
        e.reflow(Some(width));
        let mut digits = Vec::new();
        for i in 0..e.layout.len(&e.buffer) {
            let row = e.layout.row(&e.buffer, i);
            if row.column == 0 {
                digits.push(row.line);
            }
            assert!(row.cell(&e.buffer, row.chars.end, 4) <= width || row.chars.len() == 1);
            for offset in row.chars.start..=row.chars.end {
                let cell = row.cell(&e.buffer, offset, 4);
                let hit = row.hit(&e.buffer, cell, 4);
                assert_eq!(hit.head, offset);
                assert_eq!(e.layout.row_index(&e.buffer, hit), i);
            }
        }
        assert_eq!(digits, [0, 1, 2]);
    }
}

#[test]
fn tabs_snap_to_nearest_edge_and_use_logical_tab_stops() {
    let mut e = ed("\tx\ty");
    e.reflow(Some(5));
    let first = e.layout.row(&e.buffer, 0);
    assert_eq!(first.hit(&e.buffer, 1, 4).head, 0);
    assert_eq!(first.hit(&e.buffer, 3, 4).head, 1);
    assert_eq!(first.hit(&e.buffer, 4, 4).head, 1);
    let second = e.layout.row(&e.buffer, 1);
    assert_eq!(second.cell(&e.buffer, 3, 4), 3);
    assert_eq!(second.hit(&e.buffer, 99, 4).head, 4);
    e.config.tab_width = 2;
    e.reflow(Some(5));
    assert_eq!(e.layout.len(&e.buffer), 1);
}

#[test]
fn visual_movement_and_selection_across_soft_breaks() {
    let mut e = ed("abc|defghi\nabcdef");
    e.reflow(Some(4));
    e.move_cursors(Motion::Down, true);
    assert_eq!(e.copy(), "defg");
    e.move_cursors(Motion::Down, true);
    assert_eq!(e.copy(), "defghi");
    e.move_cursors(Motion::Down, true);
    assert_eq!(e.copy(), "defghi\nabc");
    e.move_cursors(Motion::PageUp(2), false);
    assert_eq!(e.cursor_line_col(), (0, 7));
    e.move_cursors(Motion::LineEnd, false);
    assert_eq!(e.primary().head, 8);
    assert_eq!(e.layout.row_index(&e.buffer, e.primary()), 1);
    e.move_cursors(Motion::LineStart, true);
    assert_eq!(e.copy(), "efgh");
    e.reflow(Some(12));
    assert_eq!(e.copy(), "efgh");
    assert_eq!(e.layout.row_index(&e.buffer, e.primary()), 0);
}

#[test]
fn edits_undo_and_disk_reload_invalidate_breaks() {
    let mut e = ed("abc|d");
    e.reflow(Some(4));
    e.insert("é");
    e.reflow(Some(4));
    assert_eq!(visual_rows(&e), [(0, "abcé".into()), (0, "d".into())]);
    e.undo();
    e.reflow(Some(4));
    assert_eq!(e.layout.len(&e.buffer), 1);
    e.redo();
    e.reflow(Some(4));
    assert_eq!(e.layout.len(&e.buffer), 2);
    let mut fresh = ed("abcdefghi");
    fresh.reflow(Some(4));
    fresh.set_text("x");
    fresh.reflow(Some(4));
    assert_eq!(visual_rows(&fresh), [(0, "x".into())]);
}

#[test]
fn preview_reflows_gutter_clicks_and_cursor_on_resize() {
    use crate::highlight::Lang;
    use egui::{Event, FontId, Key, Modifiers, PointerButton, RawInput, Rect, Shape, pos2, vec2};
    let ctx = egui::Context::default();
    let mut state = view::ViewState::default();
    let mut e = ed("abcdefghijklmnopqrstuvwxyz\nnext");
    let font = FontId::monospace(13.0);
    let mut frame = |e: &mut EditorCore, width: f32, wrap, events| {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0., 0.), vec2(width, 300.))),
            events,
            ..Default::default()
        };
        let mut cell = vec2(0., 0.);
        let out = ctx.run_ui(input, |ui| {
            cell = ui.fonts_mut(|f| vec2(f.glyph_width(&font, ' '), f.row_height(&font)));
            view::show(ui, 1, e, &mut state, Lang::Plain, font.clone(), wrap);
        });
        let texts: Vec<_> = out
            .shapes
            .iter()
            .filter_map(|shape| {
                if let Shape::Text(t) = &shape.shape {
                    Some((t.galley.text().to_owned(), t.pos))
                } else {
                    None
                }
            })
            .collect();
        let ime = out.platform_output.ime.map(|i| i.cursor_rect);
        out.drop_without_applying_deltas();
        (cell, texts, ime)
    };
    let (cell, _, _) = frame(&mut e, 500., true, vec![]);
    // Ten text columns plus the gutter (8.1 cells with its fold and change
    // lanes, #28) and a cell either side.
    let width = 20.6 * cell.x;
    let (_, texts, _) = frame(&mut e, width, true, vec![]);
    let pos = |s| texts.iter().find(|(text, _)| text == s).unwrap().1;
    assert_eq!(texts.iter().filter(|(t, _)| t == "1").count(), 1);
    assert_eq!(pos("2").y, pos("next").y);
    assert!((pos("2").y - pos("1").y - 3. * cell.y).abs() < 1.);
    let click = pos("klmnopqrst") + vec2(2. * cell.x, cell.y * 0.5);
    let button = |pressed| Event::PointerButton {
        pos: click,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    let (_, _, caret) = frame(
        &mut e,
        width,
        true,
        vec![Event::PointerMoved(click), button(true)],
    );
    assert_eq!(e.cursor_line_col(), (0, 12));
    assert!((caret.unwrap().center() - click).length() < 1.);
    frame(&mut e, width, true, vec![button(false)]);
    let down = Event::Key {
        key: Key::ArrowDown,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    };
    frame(&mut e, width, true, vec![down]);
    assert_eq!(e.cursor_line_col(), (0, 22));
    let (_, _, wide) = frame(&mut e, 500., true, vec![]);
    assert_eq!(wide.unwrap().top(), 0.);
    assert_eq!(e.cursor_line_col(), (0, 22));
    let (_, texts, _) = frame(&mut e, width, false, vec![]);
    assert!(texts.iter().any(|(t, _)| t == "abcdefghijklmnopqrstuvwxyz"));
    assert_eq!(e.text(), "abcdefghijklmnopqrstuvwxyz\nnext");
}

#[test]
fn preview_queries_only_visible_parts_of_wrapped_tokens() {
    use crate::highlight::Lang;
    use egui::{FontId, RawInput, Rect, pos2, vec2};

    let ctx = egui::Context::default();
    let mut state = view::ViewState::default();
    let mut e = ed(&format!("// {}\npackage main", "a".repeat(2_000)));
    let input = RawInput {
        screen_rect: Some(Rect::from_min_size(pos2(0., 0.), vec2(250., 120.))),
        ..Default::default()
    };
    let out = ctx.run_ui(input, |ui| {
        view::show(
            ui,
            1,
            &mut e,
            &mut state,
            Lang::Go,
            FontId::monospace(13.),
            true,
        );
    });
    out.drop_without_applying_deltas();
    let spans = e.syntax.spans();
    assert_eq!(spans.len(), 1);
    assert_eq!(spans[0].0.start, 0);
    assert!(spans[0].0.end > 0 && spans[0].0.end < e.buffer.line_end(0));
    assert!(spans[0].1.is_some());
}

#[test]
fn completion_replaces_only_the_fragment_and_undo_restores_the_caret() {
    use crate::highlight::Lang;
    use completion::{Local, Popup};

    let mut e = ed("界\tfmt.|(message)");
    e.insert("Pr");
    let mut menu = Popup::open(&e, Lang::Go, &Local, 2).unwrap();
    menu.step(false);
    assert!(menu.accept(&mut e, Lang::Go));
    assert_eq!(show(&e), "界\tfmt.Println|(message)");
    e.undo();
    assert_eq!(show(&e), "界\tfmt.Pr|(message)");
    e.redo();
    assert_eq!(show(&e), "界\tfmt.Println|(message)");
    e.undo();
    e.undo();
    assert_eq!(show(&e), "界\tfmt.|(message)");
    assert!(!e.is_dirty());
}

#[test]
fn completion_rejects_selections_multiple_cursors_and_stale_results() {
    use crate::highlight::Lang;
    use completion::{Local, Popup};

    let open = |e: &EditorCore| Popup::open(e, Lang::Go, &Local, 0);
    assert!(open(&ed("[fu]")).is_none());
    assert!(open(&ed("fu| fu|")).is_none());
    let mut e = ed("fu|");
    assert!(!open(&e).unwrap().accept(&mut e, Lang::JavaScript));
    let menu = open(&e).unwrap();
    e.set_text("fo");
    assert!(!menu.accept(&mut e, Lang::Go));
    let menu = open(&e).unwrap();
    e.move_cursors(Motion::Left, false);
    assert!(!menu.accept(&mut e, Lang::Go));
    assert_eq!(show(&e), "f|o");
    assert!(!e.is_dirty());
}

#[test]
fn completion_uses_language_and_nearby_words_without_the_current_token() {
    use crate::highlight::Lang;
    use completion::{Local, Popup};

    for (text, lang, expected) in [
        ("fu|()", Lang::Go, "func|()"),
        ("<but|>", Lang::Html, "<button|>"),
        ("font-w|: bold", Lang::Css, "font-weight|: bold"),
        ("awa| result", Lang::JavaScript, "await| result"),
        ("élève élève\nél|!", Lang::Plain, "élève élève\nélève|!"),
    ] {
        let mut e = ed(text);
        let menu = Popup::open(&e, lang, &Local, 2).unwrap();
        assert_eq!(menu.list.items.len(), 1);
        assert!(menu.accept(&mut e, lang));
        assert_eq!(show(&e), expected);
    }
    let e = ed("el|ement");
    assert!(Popup::open(&e, Lang::Plain, &Local, 2).is_none());
    let e = ed(&format!("elsewhere{}el|", "\n".repeat(51)));
    assert!(Popup::open(&e, Lang::Plain, &Local, 2).is_none());
}

#[test]
fn decorations_clip_unicode_matches_and_missing_tokens_to_wrapped_rows() {
    let mut e = ed("[é界] é界\nother");
    e.reflow(Some(4));
    let query = decorations::Occurrences::new(&e.buffer, &e.selections).unwrap();
    let top = e.layout.row(&e.buffer, 0);
    let next = e.layout.row(&e.buffer, 1);
    assert!(query.in_row(&e.buffer, &top, 4, 0..4).is_empty());
    let hits = query.in_row(&e.buffer, &next, 4, 0..4);
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0], 3..5);
    assert_eq!(decorations::on_row(&(3..3), &top), None);
    assert_eq!(decorations::on_row(&(3..3), &next), Some(3..3));
    assert_eq!(decorations::on_row(&(1..5), &top), Some(1..3));
    assert_eq!(decorations::on_row(&(1..5), &next), Some(3..5));

    e.reflow(Some(2));
    for (index, expected) in [(2, 3..4), (3, 4..5)] {
        let row = e.layout.row(&e.buffer, index);
        let hits = query.in_row(&e.buffer, &row, 4, 0..2);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0], expected);
    }
    assert!(!e.is_dirty());
}

#[test]
fn decorations_follow_syntax_edits_undo_and_embedded_scripts() {
    use crate::highlight::Lang;
    let update = |e: &mut EditorCore, lang| {
        e.syntax
            .update(&e.buffer, lang, 0..e.buffer.rope().len_bytes());
    };
    let mut e = ed("package main\nfunc café() { return|");
    update(&mut e, Lang::Go);
    let end = e.primary().head;
    assert_eq!(e.syntax.errors.len(), 1);
    assert_eq!(e.syntax.errors[0], end..end);
    e.insert(" }");
    update(&mut e, Lang::Go);
    assert!(e.syntax.errors.is_empty());
    e.undo();
    update(&mut e, Lang::Go);
    assert_eq!(e.syntax.errors.len(), 1);
    assert_eq!(e.syntax.errors[0], end..end);
    e.syntax.update(&e.buffer, Lang::Go, 0..7);
    assert!(e.syntax.errors.is_empty());

    e.set_text("<p>界</p><script>const x = ;</script>");
    update(&mut e, Lang::Html);
    assert!(
        e.syntax
            .errors
            .iter()
            .any(|r| e.buffer.slice(r.clone()) == "=")
    );
    update(&mut e, Lang::Plain);
    assert!(e.syntax.errors.is_empty());
}

#[test]
fn replace_all_over_500_matches_is_one_undo_step() {
    let text = "x = 1\n".repeat(500);
    let mut e = EditorCore::new(&text, Config::default());
    let m = crate::find::Query {
        text: "x".into(),
        ..Default::default()
    }
    .compile()
    .unwrap()
    .unwrap();
    let edits: Vec<_> = m
        .find_all(&e.text())
        .into_iter()
        .map(|h| (h.chars, "value".to_owned()))
        .collect();
    assert_eq!(edits.len(), 500);
    e.replace_ranges(&edits, None);
    assert_eq!(e.text(), "value = 1\n".repeat(500));
    e.undo();
    assert_eq!(e.text(), text, "one ⌘Z undoes all 500");
    e.redo();
    assert_eq!(e.text(), "value = 1\n".repeat(500));
}

#[test]
fn replace_ranges_places_the_cursor() {
    let mut e = EditorCore::new("aa bb aa cc", Config::default());
    e.select(9..11); // "cc"
    e.replace_ranges(&[(0..2, "x".into()), (6..8, "yyy".into())], None);
    assert_eq!(e.text(), "x bb yyy cc");
    // The selection moved with the text before it.
    assert_eq!(e.primary().range(), 9..11);
    e.replace_ranges(&[(2..4, "BB".into())], Some(0));
    assert_eq!(e.primary().head, 4, "after the replaced text");
}

// ---- folding (#28) --------------------------------------------------------

mod folding {
    use super::*;
    use crate::highlight::Lang;

    const GO: &str = "\
package main

func main() {
\ta := 1
\tb := 2
}

func other() {
}
";

    fn folded_main() -> EditorCore {
        let mut e = EditorCore::new(GO, Config::default());
        e.select(e.buffer.line_start(3)..e.buffer.line_start(3));
        e.fold_at_caret(Lang::Go);
        e.reflow(None);
        e
    }

    #[test]
    fn folding_hides_the_body_and_moves_the_caret_to_the_header() {
        let e = folded_main();
        assert_eq!(e.folds.headers(), [2]);
        assert_eq!(
            e.primary().head,
            e.buffer.line_end(2),
            "caret left the hidden body for the end of the header"
        );
        // Rows: package, blank, func main (with a, b and } hidden), blank,
        // func other, }, last empty line.
        assert_eq!(e.layout.len(&e.buffer), 7);
        assert_eq!(e.layout.row(&e.buffer, 3).line, 6);
    }

    #[test]
    fn arrows_step_over_folded_lines() {
        let mut e = folded_main();
        e.move_cursors(Motion::Down, false);
        assert_eq!(e.buffer.line_of(e.primary().head), 6, "down skips the body");
        e.move_cursors(Motion::Up, false);
        assert_eq!(e.buffer.line_of(e.primary().head), 2);
        // → at the end of the header jumps past the fold, ← comes back.
        e.move_cursors(Motion::LineEnd, false);
        e.move_cursors(Motion::Right, false);
        assert_eq!(e.primary().head, e.buffer.line_start(6));
        e.move_cursors(Motion::Left, false);
        assert_eq!(e.primary().head, e.buffer.line_end(2));
    }

    #[test]
    fn edits_above_move_folds_and_going_into_one_unfolds_it() {
        let mut e = folded_main();
        e.select(0..0);
        e.insert("// top\n");
        assert_eq!(e.folds.headers(), [3], "moved down a line");
        // Typing on the header keeps the fold.
        e.select(e.buffer.line_end(3)..e.buffer.line_end(3));
        e.insert(" ");
        assert_eq!(e.folds.headers(), [3]);
        // Selecting hidden text (find, go to line) unfolds it.
        let b = e.buffer.line_start(5);
        e.select(b..b + 1);
        assert!(e.folds.is_empty());
        // Undo and fold all / unfold all.
        e.fold_all(Lang::Go);
        assert_eq!(
            e.folds.headers(),
            [3, 8],
            "both funcs, after the added line"
        );
        e.unfold_all();
        assert!(e.folds.is_empty());
    }

    #[test]
    fn deleting_into_a_fold_unfolds_it() {
        let mut e = folded_main();
        // Caret at the end of the header; Delete removes the newline into
        // the hidden body.
        e.delete();
        assert!(e.folds.is_empty());
    }
}

// ---- Edit menu line commands (#67) ----------------------------------------

use crate::highlight::Lang;

/// Comment, check, undo and check; then comment twice and be back.
#[track_caller]
fn comments(lang: Lang, from: &str, to: &str) {
    let mut e = ed(from);
    e.toggle_comment(lang);
    assert_eq!(show(&e), to);
    e.undo();
    assert_eq!(show(&e), from, "one undo step");
    e.redo();
    e.toggle_comment(lang);
    assert_eq!(e.text(), ed(from).text(), "and off again");
}

#[test]
fn comment_line_uses_the_languages_marks() {
    comments(Lang::Go, "\tx := 1|\n", "\t// x := 1|\n");
    comments(Lang::JavaScript, "a()|", "// a()|");
    comments(Lang::Yaml, "  a: b|", "  # a: b|");
    comments(Lang::Toml, "|a = 1", "# |a = 1");
    comments(Lang::Env, "KEY=1|", "# KEY=1|");
    comments(Lang::Make, "\tgo build|", "\t# go build|");
    comments(Lang::GoMod, "require x v1|", "// require x v1|");
    comments(Lang::Html, "  <p>hi|</p>", "  <!-- <p>hi|</p> -->");
    comments(Lang::Markdown, "# Title|", "<!-- # Title| -->");
    comments(Lang::Css, "color: red;|", "/* color: red;| */");
    comments(Lang::GoTemplate, "{{.Name}}|", "{{/* {{.Name}}| */}}");
    let mut e = ed("plain|");
    e.toggle_comment(Lang::Plain);
    assert_eq!(show(&e), "plain|");
    assert!(!lines::can_comment(Lang::Plain) && lines::can_comment(Lang::Go));
}

#[test]
fn comment_line_covers_every_selected_line_at_one_column() {
    let from = "[if a {\n\n\tb()\n}\n]c()";
    let mut e = ed(from);
    e.toggle_comment(Lang::Go);
    assert_eq!(e.text(), "// if a {\n\n// \tb()\n// }\nc()");
    e.toggle_comment(Lang::Go);
    assert_eq!(e.text(), ed(from).text());
    // Some commented already: all gain marks, and lose only those.
    let mut e = ed("[// a\nb]");
    e.toggle_comment(Lang::Go);
    assert_eq!(e.text(), "// // a\n// b");
    e.toggle_comment(Lang::Go);
    assert_eq!(e.text(), "// a\nb");
    // Marks typed without the space come off too.
    let mut e = ed("//a|\n");
    e.toggle_comment(Lang::Go);
    assert_eq!(show(&e), "a|\n");
    // A line with nothing on it gets a comment to type in.
    let mut e = ed("\t|\n");
    e.toggle_comment(Lang::Go);
    assert_eq!(show(&e), "\t// |\n");
    let mut e = ed("|");
    e.toggle_comment(Lang::Css);
    assert_eq!(show(&e), "/* | */");
}

#[test]
fn comment_line_works_with_several_carets() {
    comments(Lang::Go, "a|\nb\n\tc|", "// a|\nb\n\t// c|");
    comments(Lang::Go, "a|b|c", "// a|b|c");
}

#[test]
fn a_comment_already_on_the_line_survives_being_commented() {
    comments(
        Lang::Css,
        "color: red; /* why */|",
        "/* color: red; /* why *\\/| */",
    );
    comments(
        Lang::Html,
        "<!-- a --> <b> <!-- c -->|",
        "<!-- <!-- a --\\> <b> <!-- c --\\>| -->",
    );
    comments(
        Lang::GoTemplate,
        "{{/* a */}} b|",
        "{{/* {{/* a *\\/}} b| */}}",
    );
}

#[test]
fn scripts_and_styles_in_html_use_their_own_comments() {
    let page = "<style>\np { }|\n</style>\n<script>\nrun()|\n</script>\n<p>x</p>|";
    let done =
        "<style>\n/* p { }| */\n</style>\n<script>\n// run()|\n</script>\n<!-- <p>x</p>| -->";
    comments(Lang::Html, page, done);
}

#[track_caller]
fn duplicates(from: &str, to: &str) {
    let mut e = ed(from);
    e.duplicate_lines();
    assert_eq!(show(&e), to);
    e.undo();
    assert_eq!(show(&e), from, "one undo step");
}

#[test]
fn duplicate_line_copies_below_and_moves_to_the_copy() {
    duplicates("a\nb|c\nd", "a\nbc\nb|c\nd");
    duplicates("a\nb|", "a\nb\nb|");
    duplicates("|\na", "\n|\na");
    duplicates("a\n[b\nc]\nd", "a\nb\nc\n[b\nc]\nd");
    // Ending at the start of the next line leaves that line out.
    duplicates("[a\n]b", "a\n[a\n]b");
    duplicates("a|\nb\nc|", "a\na|\nb\nc\nc|");
    duplicates("a|b|", "ab\na|b|");
    duplicates("a|\r\nb", "a\r\na|\r\nb");
}

#[test]
fn duplicating_a_folded_block_copies_all_of_it() {
    let text = "func a() {\n\tb()\n}\n";
    let mut e = ed(&format!("|{text}"));
    e.fold_lines(&[0], Lang::Go);
    assert!(!e.folds.is_empty());
    e.duplicate_lines();
    assert_eq!(e.text(), format!("{text}{text}"));
}

#[test]
fn indent_and_outdent_need_no_selection() {
    let mut e = ed("a\nb|c\nd|");
    e.indent();
    assert_eq!(show(&e), "a\n\tb|c\n\td|");
    e.outdent();
    assert_eq!(show(&e), "a\nb|c\nd|");
    e.undo();
    assert_eq!(show(&e), "a\n\tb|c\n\td|");
    // Part of a line: the line moves, the text isn't replaced as by Tab.
    let mut e = ed_with("a[b]c", spaces());
    e.indent();
    assert_eq!(show(&e), "    a[b]c");
}

#[test]
fn the_function_around_a_place_is_found_in_go_js_python_and_shell() {
    use crate::highlight::Lang;
    let go = "package main\n\n// Add adds.\nfunc Add(a, b int) int {\n\treturn a + b\n}\n\nfunc (s *S) Run() {\n\tgo func() {}()\n}\n";
    let mut core = EditorCore::new(go, Config::default());
    let at = |needle: &str| go.find(needle).unwrap();
    let text =
        |core: &mut EditorCore, at: usize| core.function_at(Lang::Go, at).map(|r| go[r].to_owned());
    assert_eq!(
        text(&mut core, at("a + b")).as_deref(),
        Some("func Add(a, b int) int {\n\treturn a + b\n}")
    );
    // A func literal inside a method: the method.
    assert_eq!(
        text(&mut core, at("go func")).as_deref(),
        Some("func (s *S) Run() {\n\tgo func() {}()\n}")
    );
    assert_eq!(text(&mut core, at("package")), None);
    assert_eq!(
        text(&mut core, at("// Add")),
        None,
        "the comment is outside"
    );

    let js = "const x = 1;\nfunction hi(n) {\n  return n;\n}\n";
    let mut core = EditorCore::new(js, Config::default());
    let r = core
        .function_at(Lang::JavaScript, js.find("return").unwrap())
        .unwrap();
    assert_eq!(&js[r], "function hi(n) {\n  return n;\n}");

    let py = "import os\n\ndef hi(n):\n    return n\n";
    let mut core = EditorCore::new(py, Config::default());
    let r = core
        .function_at(Lang::Python, py.find("return").unwrap())
        .unwrap();
    assert_eq!(&py[r], "def hi(n):\n    return n");

    let sh = "set -e\nhi() {\n  echo hi\n}\n";
    let mut core = EditorCore::new(sh, Config::default());
    let r = core
        .function_at(Lang::Shell, sh.find("echo").unwrap())
        .unwrap();
    assert_eq!(&sh[r], "hi() {\n  echo hi\n}");
    assert_eq!(core.function_at(Lang::Plain, 0), None);
}

#[test]
fn only_functions_fold_and_unfold_together() {
    use crate::highlight::Lang;
    let go = "package main\n\nimport (\n\t\"fmt\"\n)\n\ntype S struct {\n\tA int\n}\n\nfunc main() {\n\tf := func() {\n\t\tfmt.Println()\n\t}\n\tf()\n}\n\nfunc (s S) Run(\n\ta int,\n) {\n\tfmt.Println(a)\n}\n";
    let mut core = EditorCore::new(go, Config::default());
    // The user folded the struct themselves.
    core.toggle_fold(6, Lang::Go);
    core.fold_functions(Lang::Go);
    // main's body (line 10) and Run's (its `{` on line 19); not the import,
    // and not the func literal inside main.
    assert_eq!(core.folds.headers(), [6, 10, 19]);
    core.unfold_functions(Lang::Go);
    assert_eq!(core.folds.headers(), [6], "the struct fold stays");
    // Nothing to fold in a language without function folds.
    let mut plain = EditorCore::new("hello\n", Config::default());
    plain.fold_functions(Lang::Plain);
    assert!(plain.folds.headers().is_empty());
}

/// Each glyph painted in `text`'s editor, with its colour and where.
fn painted_glyphs(
    e: &mut EditorCore,
    lang: crate::highlight::Lang,
) -> Vec<(String, egui::Color32, egui::Pos2)> {
    use egui::{FontId, RawInput, Rect, Shape, pos2, vec2};
    let ctx = egui::Context::default();
    let mut state = view::ViewState::default();
    let input = RawInput {
        screen_rect: Some(Rect::from_min_size(pos2(0., 0.), vec2(600., 300.))),
        ..Default::default()
    };
    let out = ctx.run_ui(input, |ui| {
        view::show(ui, 1, e, &mut state, lang, FontId::monospace(13.0), false);
    });
    let found = out
        .shapes
        .iter()
        .filter_map(|shape| match &shape.shape {
            Shape::Text(t) => Some((
                t.galley.text().to_owned(),
                t.galley
                    .job
                    .sections
                    .first()
                    .map_or(t.fallback_color, |s| s.format.color),
                t.pos,
            )),
            _ => None,
        })
        .collect();
    out.drop_without_applying_deltas();
    found
}

#[test]
fn bookmarks_and_todos_show_in_the_gutter() {
    use egui_phosphor::regular as icon;
    let text = "package main\n\n// BOOKMARK: start here\nfunc a() {\n\t// TODO: finish\n}\n";
    let mut e = ed(text);
    let glyphs = painted_glyphs(&mut e, crate::highlight::Lang::Go);
    let c = crate::theme::c();
    let y_of = |s: &str| glyphs.iter().find(|(t, _, _)| t.contains(s)).unwrap().2.y;
    let bookmark = glyphs.iter().find(|(t, _, _)| t == icon::BOOKMARK_SIMPLE);
    let (_, colour, at) = bookmark.expect("a bookmark icon");
    assert_eq!(*colour, c.cyan);
    assert!((at.y - y_of("start here")).abs() < 4.0, "on its line");
    assert!(
        at.x < glyphs
            .iter()
            .find(|(t, _, _)| t.contains("start here"))
            .unwrap()
            .2
            .x
    );
    let todo = glyphs.iter().find(|(t, _, _)| t == icon::CHECK_SQUARE);
    let (_, colour, at) = todo.expect("a TODO icon");
    assert_eq!(*colour, c.orange);
    assert!((at.y - y_of("finish")).abs() < 4.0, "on its line");
    assert_eq!(
        glyphs
            .iter()
            .filter(|(t, _, _)| t == icon::BOOKMARK_SIMPLE || t == icon::CHECK_SQUARE)
            .count(),
        2,
        "only on marker lines"
    );
}

#[test]
fn a_breakpoint_hides_the_bookmark_icon_on_its_line() {
    use egui_phosphor::regular as icon;
    let mut e = ed("// BOOKMARK: here\nfunc a() {}\n");
    e.breakpoints.lines.insert(0);
    let glyphs = painted_glyphs(&mut e, crate::highlight::Lang::Go);
    assert!(!glyphs.iter().any(|(t, _, _)| t == icon::BOOKMARK_SIMPLE));
}

#[test]
fn links_show_in_the_gutter_too() {
    use egui_phosphor::regular as icon;
    let mut e = ed("// LINK: templates/card.gohtml\nfunc a() {}\n");
    let glyphs = painted_glyphs(&mut e, crate::highlight::Lang::Go);
    let link = glyphs.iter().find(|(t, _, _)| t == icon::LINK_SIMPLE);
    assert_eq!(link.map(|l| l.1), Some(crate::theme::c().purple));
}

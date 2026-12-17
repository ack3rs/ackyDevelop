# Interface polish (#6), first round: Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Solid disclosure triangles, a branch popup whose branch rows open their options instead of checking out, and a roomier popup with lines between its sections.

**Architecture:** One painted triangle helper in `src/widgets.rs`, used by the four places that draw open/closed arrows. The branch popup (`src/panels/branches.rs`) gains a `Row::Separator`, action icons, and keyboard and hover handling for its › submenu.

**Tech Stack:** Rust, egui, egui-phosphor 0.15 (regular). Tests: `cargo test`, the app harness in `src/app_tests.rs`.

**Spec:** GitHub issue #6, section "Agreed changes (2026-12-17)".

## Global Constraints

- The triangle is `▸` when closed and `▾` when open: filled, about 7px across, in `c.text_dim`.
- The `›` at the end of a branch row stays as it is: a phosphor `CARET_RIGHT` glyph.
- Branch popup rows are 26px tall (today 24). Each separator takes 8px of space above and below a 1px line in `c.text_dim.gamma_multiply(0.35)`, the tree guides' colour.
- The popup still stops at 60% of the window height (at most 520px) and scrolls after that.
- The hover delay before a branch's options open is 0.3s.
- The look-and-feel test (`src/editor/view.rs`, `look_and_feel_is_locked`) covers none of this and stays unchanged.

## Review Focus

- Searching: results stay a flat list with no separators or headers. Enter on a found branch opens its options.
- Moving the pointer from a branch row into its open submenu passes over other rows. The submenu must not jump to those rows within 0.3s, or close.
- Esc with a submenu open closes only the submenu. A second Esc closes the popup.
- Clicking a submenu item, such as Checkout, must not count as a click outside the popup (this already works today, so keep it working).
- ↑/↓ with a submenu open move within the submenu. Disabled items (for example "Already checked out") are skipped.

---

### Task 1: Solid disclosure triangles

**Files:**
- Modify: `src/widgets.rs`, `src/panels/file_tree.rs` (`row()`, the caret), `src/panels/bookmarks.rs` (section header caret), `src/panels/find_bar.rs` (the Replace toggle), `src/panels/branches.rs` (`draw_row`, `Row::Folder`)

**Interfaces:**
- Produces: `pub fn disclosure(painter: &egui::Painter, center: egui::Pos2, open: bool, colour: egui::Color32)` and `fn disclosure_points(center: egui::Pos2, open: bool) -> [egui::Pos2; 3]` in `src/widgets.rs`.

- [ ] **Step 1: Write the failing test** in `src/widgets.rs`'s test module (create `#[cfg(test)] mod tests` if there isn't one):

```rust
#[test]
fn disclosure_points_right_when_closed_and_down_when_open() {
    let c = egui::pos2(10.0, 10.0);
    let shut = disclosure_points(c, false);
    let tip = shut.iter().max_by(|a, b| a.x.total_cmp(&b.x)).unwrap();
    assert!(tip.x > c.x && (tip.y - c.y).abs() < 0.01, "points right: {shut:?}");
    let open = disclosure_points(c, true);
    let tip = open.iter().max_by(|a, b| a.y.total_cmp(&b.y)).unwrap();
    assert!(tip.y > c.y && (tip.x - c.x).abs() < 0.01, "points down: {open:?}");
    for p in shut.iter().chain(&open) {
        assert!((p.x - c.x).abs() <= 3.5 && (p.y - c.y).abs() <= 3.5, "about 7px across");
    }
}
```

- [ ] **Step 2:** Run `cargo test disclosure_points`. Expected: it fails to compile because `disclosure_points` doesn't exist yet.
- [ ] **Step 3: Implement.** `disclosure_points` gives an isosceles triangle inside a 7×7 box centred on `center`. `disclosure` paints it with `egui::Shape::convex_polygon(points.to_vec(), colour, egui::Stroke::NONE)`.
- [ ] **Step 4:** Replace the `CARET_DOWN`/`CARET_RIGHT` text in the four files with `widgets::disclosure(...)` at the same centre and colour:
  - File tree: `(x + 6.0, y)`.
  - Bookmarks: `(rect.left() + 8.0, y)`.
  - Branch folder rows: the glyph's position plus 4px on x, since the glyph was left-aligned.
  - Find bar: change the toggle to `ui.add(egui::Button::new("").frame_when_inactive(false).small().min_size(egui::vec2(16.0, 16.0)))` and paint the triangle at the button's `rect.center()` in `c.text_dim`. Keep its hover text and the accesskit label "Replace": add `.on_hover_text` as today, plus `response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Replace"))`.
  - Leave the branch row `›`, `branches.rs` `draw_row` `Row::Branch`, alone.
- [ ] **Step 5:** Run `cargo test`. Expected: everything passes, including any test that clicks the find bar's Replace toggle.
- [ ] **Step 6: Commit:** `git commit -m "Solid triangles for open and closed arrows (#6)" -- src/widgets.rs src/panels/file_tree.rs src/panels/bookmarks.rs src/panels/find_bar.rs src/panels/branches.rs`

### Task 2: Branch rows open their options

**Files:**
- Modify: `src/panels/branches.rs` (`BranchPopup`, `show`, the doc comment at the top)
- Test: `src/app_tests.rs`

**Interfaces:**
- Consumes: the existing `submenu(b, current) -> Vec<(String, Result<SubPick, &str>)>`.
- Produces:
  - New `BranchPopup` fields: `sub_selected: usize` (the highlighted submenu item) and `hovered: Option<(String, f64)>` (the branch under the pointer and when the pointer arrived, as `ctx.input(|i| i.time)`).
  - Test accessor: `pub fn submenu_for_test(&self) -> Option<&str>`.

Behaviour:

- **Branch rows:** a click on a branch row, or Enter or → on a selected branch, sets `submenu` to that branch, sets `selected` to that row and `sub_selected` to its first enabled item. The popup stays open and nothing runs. Action and folder rows keep today's behaviour.
- **Keyboard with the submenu open:**
  - ↑/↓ move `sub_selected` among the enabled items, wrapping around.
  - Enter runs the item at `sub_selected`, the same way a click does today.
  - ← or Esc set `submenu = None`.
- **Hover:** when the pointer has been over the same branch row for 0.3s or longer, and the pointer isn't inside the submenu's area, that row's submenu opens, as if it had been clicked. Call `ctx.request_repaint_after(Duration::from_millis(300))` while a hover is pending.
- **Highlight:** the submenu draws its `sub_selected` item with `c.accent_fill` behind it, as the main list does.

- [ ] **Step 1: Write the failing tests.**
  - Change `checking_out_from_the_popup_reloads_clean_tabs_and_guards_edited_ones`. After `h.type_text("feat")`, press Enter, then `h.frame(vec![])`.
    - Assert `h.ws().branch_popup.open`.
    - Assert `h.ws().branch_popup.submenu_for_test() == Some("feat/x")`.
    - Assert the branch is still `Some("main")`.
    - Then press Enter again. The rest of the test stays as it is: it checks out, closes the popup and reloads the clean tab.
  - Add `clicking_a_branch_opens_its_options_without_checking_out`. Use `branch_project("br-click")` and open the popup as the other tests do.
    - Run `h.click("feat/x")`.
    - Assert the popup is open, `submenu_for_test() == Some("feat/x")`, the branch is still `main`, and `h.has_button("Checkout")`.
    - Then press Esc. Assert the popup is open with `submenu_for_test() == None`.
    - Press Esc again. Assert `!open`.
  - Add `hovering_a_branch_opens_its_options`.
    - Find the row's centre with `h.button("feat/x")` and the accesskit bounds, the same way `click_nth` or `press_node` find a node.
    - Send `Event::PointerMoved` there.
    - Assert `submenu_for_test() == None` straight away.
    - Run `h.wait(0.4)`, then assert `submenu_for_test() == Some("feat/x")`.
  - Add `the_options_menu_is_driven_by_the_keyboard`.
    - Type "feat" and press Enter to open the options.
    - Press ↓, then Enter. The second enabled item of feat/x's submenu is "New Branch from 'feat/x'…".
    - Assert `h.ws().branch_popup.prompt` is `Some(Prompt::NewBranch { from: Some("feat/x"), .. })`.
- [ ] **Step 2:** Run `cargo test --bin ackydevelop branch`. Expected: the new and changed tests fail. Typing "feat" and pressing Enter checks out today, and so does clicking a branch.
- [ ] **Step 3: Implement** the behaviour above in `show()`. Keep the outside-click check as it is. Update the module doc comment so it says that a click, Enter or → opens a branch's options.
- [ ] **Step 4:** Run `cargo test`. Expected: all tests pass, including `the_branch_popups_git_actions_do_what_the_git_menu_does` and `worktrees_are_added_from_the_branch_popup_and_removed_safely`.
- [ ] **Step 5: Commit:** `git commit -m "Branch popup: a branch opens its options rather than checking out (#6)" -- src/panels/branches.rs src/app_tests.rs`

### Task 3: Room, lines and icons in the branch popup

**Files:**
- Modify: `src/panels/branches.rs` (`Row`, `ACTIONS`, `rows()`, `draw_row`, the height estimate in `show()`, the test helper `labels`)

**Interfaces:**
- Produces:
  - `Row::Separator`, which is not selectable, has no hover and is labelled `"---"` in the test helper `labels`.
  - `ACTIONS` gains an icon: `(&str /*icon*/, &str /*label*/, &str /*shortcut*/, ActionId)`.

Layout:

- **Rows** are built as:
  - Update, Commit and Push
  - `Separator`
  - New Branch, New Worktree and Checkout Tag or Revision
  - then, before each of Recent, Local and Remote that is shown, a `Separator` followed by its `Header`.
- **Search results** have no separators.
- **Icons:**
  - Update Project…: `icon::ARROW_DOWN_LEFT`
  - Commit…: `icon::GIT_COMMIT`
  - Push…: `icon::ARROW_UP_RIGHT`
  - New Branch…: `icon::PLUS`
  - New Worktree…: `icon::GIT_FORK`
  - Checkout Tag or Revision…: `icon::TAG`
- **Action rows:** the icon goes at `rect.left() + 10`, in `c.text_dim`, and the label at `rect.left() + 32`. Shortcuts stay right-aligned at `rect.right() - 8`.
- **Spacing:**
  - Rows are 26px tall.
  - A separator is 17px in all: 8px of space, a 1px line from `rect.left() + 8` to `rect.right() - 8`, then 8px of space.
  - The gap above a header drops from 4px to 0, since a separator now comes first.
  - 8px of space below the search field, up from 4px.
  - Update the height estimate in `show()` to match: 26px for a row, 17px for a separator, 22px for a header.

- [ ] **Step 1: Write the failing test** in `branches.rs` tests:

```rust
#[test]
fn sections_are_split_by_lines_but_search_is_not() {
    let p = BranchPopup::default();
    let rows = labels(&p.rows(&list(), &[]));
    assert_eq!(
        rows[..7],
        ["> Update Project…", "> Commit…", "> Push…", "---",
         "> New Branch…", "> New Worktree…", "> Checkout Tag or Revision…"]
    );
    for (i, r) in rows.iter().enumerate() {
        if r.starts_with("# ") {
            assert_eq!(rows[i - 1], "---", "a line above {r}");
        }
        if r == "---" {
            assert_ne!(rows.get(i + 1).map(String::as_str), Some("---"), "no double lines");
        }
    }
    assert_ne!(rows.last().unwrap(), "---", "no trailing line");
    let mut p = BranchPopup::default();
    p.query = "login".into();
    assert!(!labels(&p.rows(&list(), &[])).contains(&"---".to_owned()), "search is flat");
}
```

The `list()` fixture may have no Recent section, so the test checks the rules rather than where Recent sits.

- [ ] **Step 2:** Run `cargo test --bin ackydevelop sections_are_split`. Expected: it fails to compile, because there's no `Row::Separator` yet.
- [ ] **Step 3: Implement** the changes in Layout above. Separators are left out of `selectable`, the same way headers are.
- [ ] **Step 4:** Run `cargo test`. Expected: all tests pass.
- [ ] **Step 5: Check by eye.** Run the app on this repository and open the branch popup from the status bar. Check:
  - there are lines between the action groups and before Recent, Local and Remote
  - the icons and labels are in a column
  - the shortcuts are in a right-hand column
  - the popup scrolls past 60% of the window height.
- [ ] **Step 6: Commit:** `git commit -m "Branch popup: more room, lines between sections, icons on actions (#6)" -- src/panels/branches.rs`

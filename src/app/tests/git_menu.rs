//! The branch popup opened from the status bar, bottom right (#158).

use super::git::branch_project;
use super::*;

/// Where the accessibility tree puts the button labelled `label`.
fn rect_of(h: &Harness, label: &str, nth: usize) -> Rect {
    let b = h
        .nodes
        .iter()
        .filter(|(_, n)| {
            n.role() == accesskit::Role::Button
                && (n.label() == Some(label) || n.value() == Some(label))
        })
        .nth(nth)
        .unwrap_or_else(|| panic!("no {label} #{nth}"))
        .1
        .bounds()
        .unwrap();
    Rect::from_min_max(
        pos2(b.x0 as f32, b.y0 as f32),
        pos2(b.x1 as f32, b.y1 as f32),
    )
}

fn pointer_click(h: &mut Harness, at: egui::Pos2) {
    h.frame(vec![Event::PointerMoved(at)]);
    let button = |pressed| Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    h.frame(vec![button(true)]);
    h.frame(vec![button(false)]);
    h.settle();
}

/// #158: from the status bar's branch, in the bottom-right corner, a
/// branch's › options were pushed back over the popup by the screen edge
/// and drawn underneath it, so only the bottom of "Delete" showed.
#[test]
fn options_from_the_status_bar_show_on_top_and_beside_the_popup() {
    let mut h = branch_project("br-158");
    // The status bar's branch sits bottom right in a 1200 × 800 window.
    h.app.handle(
        &h.ctx.clone(),
        Action::Branches(Some((pos2(1000.0, 770.0), true))),
    );
    super::git::wait_for_branch_rows(&mut h);
    h.settle();
    let mains: Vec<Rect> = (0..)
        .map_while(|i| {
            h.nodes
                .iter()
                .filter(|(_, n)| {
                    n.role() == accesskit::Role::Button
                        && (n.label() == Some("main") || n.value() == Some("main"))
                })
                .nth(i)
                .map(|_| rect_of(&h, "main", i))
        })
        .collect();
    println!("buttons called main: {mains:?}");
    // Under Recent: the highest "main" inside the popup (the status bar's
    // own branch button is at the very bottom).
    let recent = *mains
        .iter()
        .filter(|r| r.top() < 740.0)
        .min_by(|a, b| a.top().total_cmp(&b.top()))
        .unwrap();
    pointer_click(&mut h, pos2(recent.left() + 30.0, recent.center().y));
    assert_eq!(h.ws().branch_popup.submenu_for_test(), Some("main"));
    // Move off the row onto empty space inside the popup, as a person
    // reaching for the options would pass over the popup.
    h.frame(vec![Event::PointerMoved(recent.center() + vec2(0.0, 2.0))]);
    h.settle();
    let delete = rect_of(&h, "Show Diff with Working Tree", 0);
    let on_top = h.ctx.layer_id_at(delete.center()).map(|l| l.id);
    let popup = mains
        .iter()
        .filter(|r| r.top() < 740.0)
        .fold(recent, |a, r| a.union(*r));
    println!("recent row {recent:?}\noption {delete:?}\nlayer at option: {on_top:?}");
    // Click the row's name, on the left: the part the misplaced options
    // don't cover. egui brings the popup's layer up over them.
    pointer_click(&mut h, pos2(recent.left() + 30.0, recent.center().y));
    assert_eq!(h.ws().branch_popup.submenu_for_test(), Some("main"));
    let after = h.ctx.layer_id_at(delete.center()).map(|l| l.id);
    println!(
        "after a second click in the popup: {after:?}, submenu for {:?}",
        h.ws().branch_popup.submenu_for_test()
    );
    assert_eq!(
        (on_top, after),
        (
            Some(egui::Id::unique("branch_submenu")),
            Some(egui::Id::unique("branch_submenu"))
        ),
        "the options are drawn on top"
    );
    assert!(
        delete.left() >= popup.right() || delete.right() <= popup.left(),
        "the options sit beside the popup, not over it: {delete:?} vs {popup:?}"
    );
}

/// The title bar's popup, top left: the options open to its right, on top.
#[test]
fn options_from_the_title_bar_show_to_the_right() {
    let mut h = branch_project("br-159");
    h.app.handle(
        &h.ctx.clone(),
        Action::Branches(Some((pos2(20.0, 30.0), false))),
    );
    super::git::wait_for_branch_rows(&mut h);
    h.settle();
    let recent = (0..)
        .map_while(|i| {
            h.nodes
                .iter()
                .filter(|(_, n)| {
                    n.role() == accesskit::Role::Button
                        && (n.label() == Some("main") || n.value() == Some("main"))
                })
                .nth(i)
                .map(|_| rect_of(&h, "main", i))
        })
        .filter(|r| r.top() > 40.0)
        .min_by(|a, b| a.top().total_cmp(&b.top()))
        .unwrap();
    pointer_click(&mut h, pos2(recent.left() + 30.0, recent.center().y));
    assert_eq!(h.ws().branch_popup.submenu_for_test(), Some("main"));
    h.frame(vec![Event::PointerMoved(recent.center() + vec2(0.0, 2.0))]);
    h.settle();
    let option = rect_of(&h, "Show Diff with Working Tree", 0);
    assert!(option.left() >= recent.right(), "{option:?} vs {recent:?}");
    assert_eq!(
        h.ctx.layer_id_at(option.center()).map(|l| l.id),
        Some(egui::Id::unique("branch_submenu"))
    );
}

/// How long a frame takes with the popup open on 6000 branches.
#[test]
#[ignore = "#158: a measurement, not a check"]
fn popup_frame_time_with_thousands_of_branches() {
    let mut h = branch_project("br-many");
    let dir = h.dir.clone();
    let head = String::from_utf8(
        std::process::Command::new("git")
            .arg("-C")
            .arg(&dir)
            .args(["rev-parse", "HEAD"])
            .output()
            .unwrap()
            .stdout,
    )
    .unwrap();
    let head = head.trim();
    let mut refs = String::new();
    for i in 0..3000 {
        refs.push_str(&format!("{head} refs/heads/team{}/feature-{i}\n", i % 30));
        refs.push_str(&format!(
            "{head} refs/remotes/origin/team{}/feature-{i}\n",
            i % 30
        ));
    }
    fs::write(dir.join(".git/packed-refs"), refs).unwrap();
    h.app.handle(&h.ctx.clone(), Action::Branches(None));
    h.until("6000 branches", |h| {
        h.ws().git.branches().is_some_and(|b| b.len() > 6000)
    });
    h.settle();
    let start = std::time::Instant::now();
    for _ in 0..20 {
        h.frame(vec![]);
    }
    let idle = start.elapsed() / 20;
    let start = std::time::Instant::now();
    for c in "feature-29".chars() {
        h.type_text(&c.to_string());
    }
    let typing = start.elapsed() / 10;
    h.key_with(Key::Escape, Modifiers::NONE);
    h.key_with(Key::Escape, Modifiers::NONE);
    assert!(!h.ws().branch_popup.open);
    let start = std::time::Instant::now();
    for _ in 0..20 {
        h.frame(vec![]);
    }
    let closed = start.elapsed() / 20;
    println!(
        "frame with 6000 branches: idle {idle:?}, typing in the search {typing:?}, popup closed {closed:?}"
    );
}

/// #171: rows out of sight aren't drawn, but the arrows still reach
/// them: ↑ from the top wraps to the last branch, which scrolls into view.
#[test]
fn long_lists_draw_what_is_in_view_and_the_arrows_reach_the_rest() {
    let mut h = branch_project("br-171");
    let dir = h.dir.clone();
    let head = String::from_utf8(
        std::process::Command::new("git")
            .arg("-C")
            .arg(&dir)
            .args(["rev-parse", "HEAD"])
            .output()
            .unwrap()
            .stdout,
    )
    .unwrap();
    let refs: String = (0..400)
        .map(|i| format!("{} refs/remotes/origin/many-{i:03}\n", head.trim()))
        .collect();
    fs::write(dir.join(".git/packed-refs"), refs).unwrap();
    h.app.handle(&h.ctx.clone(), Action::Branches(None));
    h.until("the list", |h| {
        h.ws().git.branches().is_some_and(|b| b.len() > 400)
    });
    h.settle();
    let drawn = |h: &Harness, name: &str| {
        h.nodes.iter().any(|(_, n)| {
            n.role() == accesskit::Role::Button && n.label().is_some_and(|l| l.ends_with(name))
        })
    };
    assert!(!drawn(&h, "many-399"), "not drawn while out of sight");
    // ↑ past the first row wraps to the last, far out of sight.
    let mut reached = false;
    for _ in 0..30 {
        h.key_with(Key::ArrowUp, Modifiers::NONE);
        h.settle();
        if drawn(&h, "many-399") {
            reached = true;
            break;
        }
    }
    assert!(reached, "scrolled to and drawn");
}

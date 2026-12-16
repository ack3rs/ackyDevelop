//! Desktop notifications (#37): a terminal program asked for one (OSC 9 or
//! OSC 777, e.g. `printf '\e]9;Tests done\a'` after a long `go test`).
//!
//! On macOS they go through the UserNotifications framework, which only
//! works for a bundled app (`make app`): macOS asks the user once whether
//! ackyDevelop may notify. An unbundled build (`cargo run`) has no bundle
//! identifier and the framework would throw, so there it returns false and
//! nothing is shown. The app never bounces the Dock icon instead.

/// Post a notification. Returns false when this build can't.
#[cfg(target_os = "macos")]
pub fn post(title: &str, body: &str) -> bool {
    use block2::RcBlock;
    use objc2::runtime::Bool;
    use objc2_foundation::{NSBundle, NSError, NSString};
    use objc2_user_notifications::{
        UNAuthorizationOptions, UNMutableNotificationContent, UNNotificationRequest,
        UNUserNotificationCenter,
    };
    use std::sync::atomic::{AtomicU64, Ordering};

    if NSBundle::mainBundle().bundleIdentifier().is_none() {
        return false;
    }
    let center = UNUserNotificationCenter::currentNotificationCenter();
    // Asks the user the first time; afterwards answers at once.
    let asked = RcBlock::new(|_granted: Bool, _err: *mut NSError| {});
    center.requestAuthorizationWithOptions_completionHandler(
        UNAuthorizationOptions::Alert | UNAuthorizationOptions::Sound,
        &asked,
    );
    let content = UNMutableNotificationContent::new();
    content.setTitle(&NSString::from_str(if title.is_empty() {
        "Terminal"
    } else {
        title
    }));
    content.setBody(&NSString::from_str(body));
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let id = format!("terminal-{}", NEXT.fetch_add(1, Ordering::Relaxed));
    let request = UNNotificationRequest::requestWithIdentifier_content_trigger(
        &NSString::from_str(&id),
        &content,
        None,
    );
    center.addNotificationRequest_withCompletionHandler(&request, None);
    true
}

#[cfg(not(target_os = "macos"))]
pub fn post(_title: &str, _body: &str) -> bool {
    false
}

#[cfg(test)]
mod tests {
    #[test]
    fn an_unbundled_build_declines_instead_of_crashing() {
        // The test binary has no bundle identifier, like `cargo run`.
        assert!(!super::post("ackyDevelop test", "not shown"));
    }
}

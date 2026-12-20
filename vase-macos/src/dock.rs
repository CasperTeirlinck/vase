//! Read which apps show a Dock notification badge by scraping the Dock's Accessibility tree: each dock item's `AXStatusLabel` holds the red badge's text (empty when unbadged).
//! No public API reads another app's Dock badge.

use std::cell::RefCell;
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::Once;

use accessibility_sys::{kAXErrorSuccess, AXUIElementCopyAttributeValue, AXUIElementCreateApplication, AXUIElementRef};
use core_foundation::array::CFArray;
use core_foundation::base::{CFRelease, CFType, CFTypeRef, TCFType};
use core_foundation::string::CFString;
use objc2::rc::Retained;
use objc2::runtime::NSObject;
use objc2::{define_class, msg_send, sel, AnyThread};
use objc2_app_kit::{NSApplicationActivationPolicy, NSRunningApplication, NSWorkspace, NSWorkspaceDidLaunchApplicationNotification, NSWorkspaceDidTerminateApplicationNotification};
use objc2_foundation::NSNotification;

thread_local! {
    /// The names that the last scan in `running_apps` found.
    static RUNNING: RefCell<Vec<String>> = RefCell::default();
}
/// Set when an app launches or quits, so the next `running_apps` call rescans. Starts set, for the first scan.
static APPS_CHANGED: AtomicBool = AtomicBool::new(true);
static OBSERVE_APPS: Once = Once::new();

define_class!(
    // SAFETY: NSObject has no subclassing requirements and AppsObserver holds no Rust Drop state.
    #[unsafe(super(NSObject))]
    #[name = "VaseAppsObserver"]
    struct AppsObserver;

    impl AppsObserver {
        #[unsafe(method(appsChanged:))]
        fn apps_changed(&self, _note: &NSNotification) {
            APPS_CHANGED.store(true, Ordering::Relaxed);
        }
    }
);

/// Flag `APPS_CHANGED` on every app launch and quit.
fn observe_apps() {
    let observer: Retained<AppsObserver> = unsafe { msg_send![super(AppsObserver::alloc().set_ivars(())), init] };
    let center = NSWorkspace::sharedWorkspace().notificationCenter();
    for name in unsafe { [NSWorkspaceDidLaunchApplicationNotification, NSWorkspaceDidTerminateApplicationNotification] } {
        unsafe { center.addObserver_selector_name_object(&observer, sel!(appsChanged:), Some(name), None) };
    }
    // The notification center holds its observers weakly, so keep this one for the program's lifetime.
    std::mem::forget(observer);
}

/// Display names of every running app the Dock lists: the ones with a regular activation policy, so
/// agents and background processes are left out.
pub fn running_apps() -> Vec<String> {
    // Reading any property of a running app makes LaunchServices fetch them all, so rescan only when an app launches
    // or quits. An app that changes its activation policy while running shows up at the next launch or quit.
    OBSERVE_APPS.call_once(observe_apps);
    RUNNING.with_borrow_mut(|names| {
        if APPS_CHANGED.swap(false, Ordering::Relaxed) {
            let apps = NSWorkspace::sharedWorkspace().runningApplications();
            *names = apps.iter().filter(|app| app.activationPolicy() == NSApplicationActivationPolicy::Regular).filter_map(|app| app.localizedName().map(|n| n.to_string())).collect();
        }
        names.clone()
    })
}

/// Display names of apps whose Dock icon currently carries a badge.
pub fn badged_apps() -> HashSet<String> {
    let mut out = HashSet::new();
    let Some(pid) = dock_pid() else { return out };
    unsafe {
        let app = AXUIElementCreateApplication(pid);
        if app.is_null() {
            return out;
        }
        // Dock → its list(s) → the application dock items.
        if let Some(lists) = ax_children(app) {
            for list in lists.iter() {
                let list_el = list.as_CFTypeRef() as AXUIElementRef;
                let Some(items) = ax_children(list_el) else { continue };
                for item in items.iter() {
                    let item_el = item.as_CFTypeRef() as AXUIElementRef;
                    let badged = ax_string(item_el, "AXStatusLabel").is_some_and(|s| !s.trim().is_empty());
                    if badged {
                        if let Some(title) = ax_string(item_el, "AXTitle") {
                            out.insert(title);
                        }
                    }
                }
            }
        }
        CFRelease(app as CFTypeRef);
    }
    out
}

const DOCK: &str = "com.apple.dock";
/// The Dock's pid from the last lookup, 0 before the first.
static DOCK_PID: AtomicI32 = AtomicI32::new(0);

fn dock_pid() -> Option<i32> {
    // The Dock relaunches under a new pid (after `killall Dock`, for one), so confirm the cached pid is still the Dock
    // before falling back to a scan of every running app.
    let cached = DOCK_PID.load(Ordering::Relaxed);
    if NSRunningApplication::runningApplicationWithProcessIdentifier(cached).is_some_and(|a| a.bundleIdentifier().is_some_and(|id| id.to_string() == DOCK)) {
        return Some(cached);
    }
    let apps = NSWorkspace::sharedWorkspace().runningApplications();
    let pid = apps.iter().find_map(|a| (a.bundleIdentifier()?.to_string() == DOCK).then(|| a.processIdentifier()))?;
    DOCK_PID.store(pid, Ordering::Relaxed);
    Some(pid)
}

/// The `AXChildren` of `el` as a CFArray.
unsafe fn ax_children(el: AXUIElementRef) -> Option<CFArray<CFType>> {
    let attr = CFString::from_static_string("AXChildren");
    let mut value: CFTypeRef = std::ptr::null();
    if AXUIElementCopyAttributeValue(el, attr.as_concrete_TypeRef(), &mut value) != kAXErrorSuccess || value.is_null() {
        return None;
    }
    Some(CFArray::wrap_under_create_rule(value as _))
}

unsafe fn ax_string(el: AXUIElementRef, attr: &str) -> Option<String> {
    let attr = CFString::new(attr);
    let mut value: CFTypeRef = std::ptr::null();
    if AXUIElementCopyAttributeValue(el, attr.as_concrete_TypeRef(), &mut value) != kAXErrorSuccess || value.is_null() {
        return None;
    }
    Some(CFString::wrap_under_create_rule(value as _).to_string())
}

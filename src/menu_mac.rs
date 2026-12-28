//! Adds "Close Tab" to the web view's own menu of the right mouse button.
use objc2::ffi::class_addMethod;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, Imp, NSObject, Sel};
use objc2::{AnyThread, DefinedClass, MainThreadMarker, define_class, msg_send, sel};
use objc2_app_kit::{NSEvent, NSMenu, NSMenuItem, NSView};
use objc2_foundation::NSString;
use std::cell::OnceCell;
use wry::{WebView, WebViewExtMacOS};

define_class!(
    #[unsafe(super(NSObject))]
    #[ivars = Box<dyn Fn()>]
    struct Target;

    impl Target {
        #[unsafe(method(closeTab:))]
        fn close_tab(&self, _: Option<&NSObject>) {
            (self.ivars())();
        }
    }
);

thread_local! {
    /// A menu item does not hold on to its target.
    static TARGET: OnceCell<Retained<Target>> = const { OnceCell::new() };
}

/// AppKit calls this just before it shows the menu WebKit has made.
extern "C-unwind" fn will_open(this: &NSView, _: Sel, menu: &NSMenu, event: &NSEvent) {
    // SAFETY: this is the method being replaced, with its own arguments.
    let _: () = unsafe { msg_send![super(this, this.class().superclass().unwrap()), willOpenMenu: menu, withEvent: event] };
    let Some(mtm) = MainThreadMarker::new() else { return };
    TARGET.with(|t| {
        let Some(target) = t.get() else { return };
        let item = NSMenuItem::new(mtm);
        item.setTitle(&NSString::from_str("Close Tab"));
        // SAFETY: the target lives as long as the thread and has this method.
        unsafe {
            item.setTarget(Some(target));
            item.setAction(Some(sel!(closeTab:)));
        }
        if menu.numberOfItems() > 0 {
            menu.addItem(&NSMenuItem::separatorItem(mtm));
        }
        menu.addItem(&item);
    });
    #[cfg(feature = "ui-test")]
    test::opened(menu);
}

/// `close` runs when the item is chosen. Call this once, on the main thread.
pub fn add_close_item(v: &WebView, close: impl Fn() + 'static) {
    let target = Target::alloc().set_ivars(Box::new(close));
    // SAFETY: a plain NSObject.
    let target: Retained<Target> = unsafe { msg_send![super(target), init] };
    let _ = TARGET.with(|t| t.set(target));
    let class: &AnyClass = v.webview().class();
    // SAFETY: the function has the signature that the type string says: nothing returned; self, the
    // selector and two objects taken. Only this subclass made by wry changes, not WKWebView.
    let added = unsafe {
        let f: extern "C-unwind" fn(&NSView, Sel, &NSMenu, &NSEvent) = will_open;
        class_addMethod(std::ptr::from_ref(class).cast_mut(), sel!(willOpenMenu:withEvent:), std::mem::transmute::<_, Imp>(f), c"v@:@@".as_ptr())
    };
    debug_assert!(added.as_bool());
}

/// A real right click, and a choice from the menu that opens.
#[cfg(feature = "ui-test")]
pub mod test {
    use super::*;
    use objc2_app_kit::{NSEventModifierFlags, NSEventType};
    use objc2_foundation::{NSArray, NSPoint, ns_string};

    pub fn right_click(v: &WebView, (x, y): (f64, f64)) {
        let w = v.ns_window();
        let at = NSPoint::new(x, w.frame().size.height - y);
        let e = NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
            NSEventType::RightMouseDown, at, NSEventModifierFlags::empty(), 0.0, w.windowNumber(), None, 0, 1, 1.0,
        );
        w.sendEvent(&e.unwrap());
    }

    pub fn opened(menu: &NSMenu) {
        let n = menu.numberOfItems();
        let titles: Vec<_> = (0..n).filter_map(|i| menu.itemAtIndex(i)).map(|i| if i.isSeparatorItem() { "-".into() } else { i.title().to_string() }).collect();
        eprintln!("page: SHOWS menu {}", titles.join("|"));
        // Once the menu is up, choose its last item and close it.
        let modes = NSArray::from_slice(&[ns_string!("NSEventTrackingRunLoopMode")]);
        // SAFETY: the menu has both methods, and AppKit keeps it alive while it is open.
        unsafe {
            let _: () = msg_send![menu, performSelector: sel!(cancelTracking), withObject: None::<&NSObject>, afterDelay: 0.05f64, inModes: &*modes];
        }
        let item = menu.itemAtIndex(n - 1).unwrap();
        assert!(item.isEnabled());
        menu.performActionForItemAtIndex(n - 1);
    }
}

//! Saves the page as a paginated PDF through the macOS print system, without its dialog.
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Bool, NSObject};
use objc2::{AnyThread, DefinedClass, define_class, msg_send, sel};
use objc2_app_kit::{NSPrintInfo, NSPrintJobSavingURL, NSPrintOperation, NSPrintSaveJob};
use objc2_foundation::{NSString, NSURL};
use std::path::Path;
use wry::{WebView, WebViewExtMacOS};

/// Margin on every side of the paper, in points.
const MARGIN: f64 = 48.0;

define_class!(
    #[unsafe(super(NSObject))]
    #[ivars = Box<dyn Fn(bool) + Send + Sync>]
    pub struct Done;

    impl Done {
        #[unsafe(method(printOperationDidRun:success:contextInfo:))]
        fn did_run(&self, _: &NSPrintOperation, success: Bool, _: *mut std::ffi::c_void) {
            (self.ivars())(success.as_bool());
        }
    }
);

/// Starts saving; `done` hears whether it worked. The result must be kept until then, because the
/// print operation does not hold on to it.
pub fn save(webview: &WebView, path: &Path, done: impl Fn(bool) + Send + Sync + 'static) -> Retained<Done> {
    let this = Done::alloc().set_ivars(Box::new(done));
    let this: Retained<Done> = unsafe { msg_send![super(this), init] };
    let info = NSPrintInfo::new();
    info.setTopMargin(MARGIN);
    info.setBottomMargin(MARGIN);
    info.setLeftMargin(MARGIN);
    info.setRightMargin(MARGIN);
    info.setHorizontallyCentered(false);
    info.setVerticallyCentered(false);
    let url = NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy()));
    let view = webview.webview();
    unsafe {
        info.setJobDisposition(NSPrintSaveJob);
        let dict = info.dictionary();
        let _: () = msg_send![&dict, setObject: &*url, forKey: NSPrintJobSavingURL];
        let op = view.printOperationWithPrintInfo(&info);
        op.setShowsPrintPanel(false);
        op.setShowsProgressPanel(false);
        // The page is drawn by another process, whose answers need this thread's event loop.
        op.setCanSpawnSeparateThread(true);
        // WebKit hands out this view without a size, which leaves nothing to draw on.
        if let Some(v) = op.view() {
            v.setFrame(view.bounds());
        }
        let target: &AnyObject = &this;
        op.runOperationModalForWindow_delegate_didRunSelector_contextInfo(
            &webview.ns_window(),
            Some(target),
            Some(sel!(printOperationDidRun:success:contextInfo:)),
            std::ptr::null_mut(),
        );
    }
    this
}

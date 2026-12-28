//! Saves the page as a paginated PDF through GTK's "Print to File" printer, without a dialog.
use gtk::glib;
use std::cell::Cell;
use std::path::Path;
use std::rc::Rc;
use webkit2gtk::{PrintOperation, PrintOperationExt};
use wry::{WebView, WebViewExtUnix};

/// Margin on every side of the paper, in points.
const MARGIN: f64 = 48.0;

/// Starts saving; `done` hears whether it worked. The result must be kept until then.
pub fn save(webview: &WebView, path: &Path, done: impl Fn(bool) + 'static) -> Option<PrintOperation> {
    let Ok(uri) = glib::filename_to_uri(path, None) else {
        done(false);
        return None;
    };
    let settings = gtk::PrintSettings::new();
    // GTK knows this printer only by its translated name.
    settings.set_printer(&glib::dgettext(Some("gtk30"), "Print to File"));
    settings.set(gtk::PRINT_SETTINGS_OUTPUT_FILE_FORMAT, Some("pdf"));
    settings.set(gtk::PRINT_SETTINGS_OUTPUT_URI, Some(&uri));
    let setup = gtk::PageSetup::new();
    setup.set_top_margin(MARGIN, gtk::Unit::Points);
    setup.set_bottom_margin(MARGIN, gtk::Unit::Points);
    setup.set_left_margin(MARGIN, gtk::Unit::Points);
    setup.set_right_margin(MARGIN, gtk::Unit::Points);
    let op = PrintOperation::new(&webview.webview());
    op.set_print_settings(&settings);
    op.set_page_setup(&setup);
    // "finished" also follows "failed".
    let failed = Rc::new(Cell::new(false));
    let f = failed.clone();
    op.connect_failed(move |_, e| {
        eprintln!("print: {e}");
        f.set(true);
    });
    let path = path.to_owned();
    op.connect_finished(move |_| done(!failed.get() && path.is_file()));
    op.print();
    Some(op)
}

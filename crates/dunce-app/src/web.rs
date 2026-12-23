//! The browser build's entry point, and what the page hands over between frames.

use crate::app::App;
use crate::cli::Options;
use crate::shell::Shell;
use wasm_bindgen::{prelude::*, JsCast};

#[wasm_bindgen]
extern "C" {
    /// The editor drew its first frame: the page hides its loading message.
    #[wasm_bindgen(js_namespace = dunceHost, js_name = ready)]
    fn host_ready();
    /// The editor cannot go on; the page says so and offers a reload.
    #[wasm_bindgen(js_namespace = dunceHost, js_name = failed)]
    fn host_failed(why: &str);
}

thread_local! {
    static STOPPED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub fn start() {
    dunce_platform::web::spawn_local(async {
        if let Err(why) = run().await {
            host_failed(&why);
        }
    });
}

async fn run() -> Result<(), String> {
    dunce_platform::web::start().await?;
    let canvas = web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| d.get_element_by_id("editor"))
        .and_then(|e| e.dyn_into::<web_sys::HtmlCanvasElement>().ok())
        .ok_or("the page has no canvas")?;
    let runner = eframe::WebRunner::new();
    // after eframe's own hook, which stops the frame loop
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        previous(info);
        // later panics are only the aftermath, such as locks the first one left held
        if STOPPED.replace(true) {
            return;
        }
        host_failed(&crate::crash::payload_message(info.payload()));
    }));
    runner
        .start(
            canvas,
            eframe::WebOptions::default(),
            Box::new(|cc| {
                let ctx = cc.egui_ctx.clone();
                dunce_platform::web::set_wake(move || ctx.request_repaint());
                Ok(Box::new(Shell::new(cc, Options::default())))
            }),
        )
        .await
        .map_err(|e| e.as_string().unwrap_or_else(|| "the browser offers neither WebGPU nor WebGL 2".into()))?;
    host_ready();
    Ok(())
}

/// Files dropped on the page or pasted, and storage problems. Once per frame.
pub fn poll(app: &mut App) {
    let files = dunce_platform::web::take_files();
    if !files.is_empty() {
        if app.home.is_some() {
            crate::home::import(app, &files);
        } else {
            crate::clipboard::external::paste_files(app, files, None);
        }
    }
    if let Some(e) = dunce_platform::web::take_error() {
        app.show_toast(e, true);
    }
}

//! `js/early.js`, which took files before the app was here and still hears
//! every drop, paste and choice.

use wasm_bindgen::prelude::*;
use web_sys::js_sys::{Array, Reflect};

use crate::bench::Bench;

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_namespace = early)]
    pub fn pick(from: &str, to: &str, folder: bool);

    #[wasm_bindgen(thread_local_v2, js_name = early)]
    static EARLY: JsValue;
}

fn files(list: &JsValue) -> Vec<web_sys::File> {
    let list = Array::from(list);
    list.iter().filter_map(|f| f.dyn_into().ok()).collect()
}

fn asked(to: &JsValue) -> Option<String> {
    to.as_string().filter(|to| !to.is_empty())
}

/// Takes over from the page: what is waiting there comes in, and what comes
/// later comes straight here.
pub fn take_over(bench: Bench) {
    let early = EARLY.with(JsValue::clone);
    let take = Closure::<dyn Fn(JsValue, String, JsValue, JsValue)>::new(
        move |list: JsValue, how: String, _from: JsValue, to: JsValue| {
            bench.take(files(&list), &how, asked(&to));
        },
    );
    let _ = Reflect::set(&early, &"take".into(), &take.into_js_value());
    let empty = Closure::<dyn Fn()>::new(move || bench.say("That folder is empty."));
    let _ = Reflect::set(&early, &"empty".into(), &empty.into_js_value());

    let waiting = Reflect::get(&early, &"files".into()).unwrap_or_default();
    let waiting: Vec<Array> = Array::from(&waiting)
        .iter()
        .map(|w| Array::from(&w))
        .collect();
    if let Some(last) = waiting.last() {
        let to = asked(&last.get(2));
        let files = waiting
            .iter()
            .filter_map(|w| w.get(0).dyn_into().ok())
            .collect();
        bench.take(files, "pick", to);
    }
    let samples = Reflect::get(&early, &"samples".into()).unwrap_or_default();
    if samples.is_truthy() {
        bench.samples();
    }
}

//! What Leptos calls to stream to and from a server, which this site hasn't
//! got. See CHANGES.txt.

use futures_util::stream::{Pending, Stream};
use wasm_bindgen::JsValue;
use web_sys::ReadableStream as Raw;

pub struct ReadableStream(Raw);

impl ReadableStream {
    pub fn from_raw(raw: Raw) -> Self {
        Self(raw)
    }

    pub fn from_stream<S>(_: S) -> Self
    where
        S: Stream<Item = Result<JsValue, JsValue>> + 'static,
    {
        wasm_bindgen::throw_str("This site has no server to stream to.")
    }

    pub fn into_raw(self) -> Raw {
        self.0
    }

    pub fn into_stream(self) -> Pending<Result<JsValue, JsValue>> {
        wasm_bindgen::throw_str("This site has no server to stream from.")
    }
}


//! The page's files as sources and sinks. `js/port.js` is the other side.

use std::io::{self, Read, Seek, SeekFrom};
use std::rc::Rc;

use converter::io::{Sink, Source};
use formats::Fault;
use send_wrapper::SendWrapper;
use wasm_bindgen::prelude::*;

#[wasm_bindgen]
extern "C" {
    pub type Port;
    #[wasm_bindgen(method, catch)]
    fn size(this: &Port, file: u32) -> Result<f64, JsValue>;
    #[wasm_bindgen(method, catch)]
    fn read(this: &Port, file: u32, at: f64, into: &mut [u8]) -> Result<u32, JsValue>;
    #[wasm_bindgen(method, catch)]
    fn begin(this: &Port, name: &str) -> Result<(), JsValue>;
    #[wasm_bindgen(method, catch)]
    fn write(this: &Port, chunk: &[u8]) -> Result<(), JsValue>;
    #[wasm_bindgen(method, catch)]
    fn body(this: &Port) -> Result<(), JsValue>;
    #[wasm_bindgen(method, catch)]
    fn patch(this: &Port, at: f64, bytes: &[u8]) -> Result<(), JsValue>;
    #[wasm_bindgen(method)]
    fn step(this: &Port, done: f64, total: f64);

    #[wasm_bindgen(js_name = String)]
    fn text_of(value: &JsValue) -> String;
}

/// Sources have to be `Send`. A worker has only one thread, so this one never
/// leaves it.
pub type Shared = SendWrapper<Rc<Port>>;

pub fn share(port: Port) -> Shared {
    SendWrapper::new(Rc::new(port))
}

/// A result goes straight on to the next engine, whose fault arrives here as
/// JSON text.
fn fault(e: JsValue) -> Fault {
    let text = e.as_string();
    text.as_deref()
        .and_then(|t| serde_json::from_str(t).ok())
        .unwrap_or_else(|| text.unwrap_or_else(|| text_of(&e)).into())
}

const AHEAD: usize = 256 * 1024;

pub struct FromPage {
    port: Shared,
    file: u32,
    length: u64,
    at: u64,
    /// What was read ahead, and where it starts.
    ahead: Vec<u8>,
    from: u64,
}

impl FromPage {
    pub fn open(port: Shared, file: u32) -> Result<Self, Fault> {
        let length = port.size(file).map_err(fault)? as u64;
        Ok(Self {
            port,
            file,
            length,
            at: 0,
            ahead: Vec::new(),
            from: 0,
        })
    }

    fn fetch(&self, at: u64, into: &mut [u8]) -> io::Result<usize> {
        self.port
            .read(self.file, at as f64, into)
            .map(|n| n as usize)
            .map_err(|e| io::Error::other(fault(e)))
    }
}

impl Read for FromPage {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        if into.len() >= AHEAD {
            let n = self.fetch(self.at, into)?;
            self.at += n as u64;
            return Ok(n);
        }
        let held = self.from..self.from + self.ahead.len() as u64;
        if !held.contains(&self.at) {
            let mut ahead = std::mem::take(&mut self.ahead);
            ahead.resize(AHEAD, 0);
            let n = self.fetch(self.at, &mut ahead)?;
            ahead.truncate(n);
            self.ahead = ahead;
            self.from = self.at;
        }
        let rest = &self.ahead[(self.at - self.from) as usize..];
        let n = rest.len().min(into.len());
        into[..n].copy_from_slice(&rest[..n]);
        self.at += n as u64;
        Ok(n)
    }
}

impl Seek for FromPage {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let at = match to {
            SeekFrom::Start(n) => Some(n),
            SeekFrom::End(n) => self.length.checked_add_signed(n),
            SeekFrom::Current(n) => self.at.checked_add_signed(n),
        };
        self.at = at.ok_or(io::ErrorKind::InvalidInput)?;
        Ok(self.at)
    }
}

impl Source for FromPage {
    fn len(&self) -> u64 {
        self.length
    }
}

/// Crossing over costs more than copying, so small writes are gathered.
const GATHER: usize = 256 * 1024;

pub struct ToPage {
    port: Shared,
    gathered: Vec<u8>,
}

impl ToPage {
    pub fn new(port: Shared) -> Self {
        Self {
            port,
            gathered: Vec::new(),
        }
    }

    pub fn flush(&mut self) -> Result<(), Fault> {
        if self.gathered.is_empty() {
            return Ok(());
        }
        let sent = self.port.write(&self.gathered).map_err(fault);
        self.gathered.clear();
        sent
    }
}

impl Sink for ToPage {
    fn begin(&mut self, name: &str) -> Result<(), Fault> {
        self.flush()?;
        self.port.begin(name).map_err(fault)
    }

    fn write(&mut self, chunk: &[u8]) -> Result<(), Fault> {
        if self.gathered.len() + chunk.len() > GATHER {
            self.flush()?;
        }
        if chunk.len() >= GATHER {
            return self.port.write(chunk).map_err(fault);
        }
        self.gathered.extend_from_slice(chunk);
        Ok(())
    }

    fn body(&mut self) -> Result<(), Fault> {
        self.flush()?;
        self.port.body().map_err(fault)
    }

    fn patch(&mut self, at: u64, bytes: &[u8]) -> Result<(), Fault> {
        self.flush()?;
        self.port.patch(at as f64, bytes).map_err(fault)
    }

    fn step(&mut self, done: u64, total: u64) {
        self.port.step(done as f64, total as f64);
    }
}

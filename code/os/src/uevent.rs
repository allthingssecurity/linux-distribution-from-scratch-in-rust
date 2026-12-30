//! The kernel's device messages ("uevents"). Each one is text in pieces
//! that end with a zero byte: first ACTION@DEVPATH, then KEY=VALUE pairs.
//!   add@/devices/.../block/vda \0 ACTION=add \0 SUBSYSTEM=block \0 ...

/// One device message: what happened, to which device, and the pairs.
pub struct Event {
    pub head: String,
    pub pairs: Vec<(String, String)>,
}

impl Event {
    /// The value of KEY, or "" if the message has none.
    pub fn get(&self, key: &str) -> &str {
        self.pairs.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str()).unwrap_or("")
    }
}

/// Split the bytes of one message into its head and its pairs.
pub fn parse(bytes: &[u8]) -> Event {
    let mut pieces =
        bytes.split(|&b| b == 0).filter(|p| !p.is_empty()).map(|p| String::from_utf8_lossy(p).into_owned());
    let head = pieces.next().unwrap_or_default();
    let pairs = pieces
        .filter_map(|piece| piece.split_once('=').map(|(k, v)| (k.to_string(), v.to_string())))
        .collect();
    Event { head, pairs }
}

/// The bytes of a message as text: each zero byte shown as \0, and a new
/// line after it.
pub fn show_raw(bytes: &[u8]) -> String {
    let mut text = String::new();
    for piece in bytes.split(|&b| b == 0).filter(|p| !p.is_empty()) {
        text += &String::from_utf8_lossy(piece);
        text += "\\0\n";
    }
    text
}

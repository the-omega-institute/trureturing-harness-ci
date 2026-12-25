/// Target executable carried inside the installed command suite.
pub static GH: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/gh"));

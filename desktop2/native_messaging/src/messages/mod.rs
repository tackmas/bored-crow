


use serde::{Deserialize, Serialize};



#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(tag = "ty", content = "websites")]
pub enum ServerMessage<T> {
    #[serde(rename = "block")]
    BlockWebsites(T),
    #[serde(rename = "unblock")]
    UnblockWebsites(T)
} 

pub struct BrowserNames(pub Vec<String>);


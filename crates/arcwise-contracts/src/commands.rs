use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{RunId, SessionId};

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SubmitTextCommand {
    pub session_id: SessionId,
    pub text: String,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StopRunCommand {
    pub run_id: RunId,
}

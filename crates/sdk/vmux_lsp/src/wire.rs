use serde_json::Value;

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(untagged)]
pub enum RequestId {
    Number(i64),
    String(String),
}

pub struct JsonRpcReply(pub Value);

impl From<(&RequestId, Value)> for JsonRpcReply {
    fn from((id, result): (&RequestId, Value)) -> Self {
        Self(serde_json::json!({ "jsonrpc": "2.0", "id": id, "result": result }))
    }
}

impl From<(&RequestId, ErrorCode)> for JsonRpcReply {
    fn from((id, code): (&RequestId, ErrorCode)) -> Self {
        let (code, message) = match code {
            ErrorCode::MethodNotFound => (-32601, "method not found"),
            ErrorCode::InvalidParams => (-32602, "invalid params"),
            ErrorCode::RequestCancelled => (-32800, "request cancelled"),
        };
        Self(serde_json::json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": { "code": code, "message": message },
        }))
    }
}

impl TryFrom<&RequestId> for i64 {
    type Error = ();

    fn try_from(id: &RequestId) -> Result<Self, Self::Error> {
        match id {
            RequestId::Number(n) => Ok(*n),
            RequestId::String(s) => s.parse().map_err(|_| ()),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorCode {
    MethodNotFound,
    InvalidParams,
    RequestCancelled,
}

pub enum Incoming {
    Response {
        id: RequestId,
        body: Value,
    },
    Request {
        id: RequestId,
        method: String,
        params: Value,
    },
    Notification {
        method: String,
        params: Value,
    },
    Invalid,
}

impl From<Value> for Incoming {
    fn from(mut msg: Value) -> Self {
        let id = msg.get("id").and_then(|value| {
            if let Some(n) = value.as_i64() {
                Some(RequestId::Number(n))
            } else {
                value.as_str().map(|s| RequestId::String(s.to_string()))
            }
        });
        let Some(method) = msg.get("method").and_then(|v| v.as_str()).map(String::from) else {
            return match id {
                Some(id) => Self::Response { id, body: msg },
                None => Self::Invalid,
            };
        };
        let params = msg
            .get_mut("params")
            .map(Value::take)
            .unwrap_or(Value::Null);
        match id {
            Some(id) => Self::Request { id, method, params },
            None => Self::Notification { method, params },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn request_carries_both_id_and_method() {
        let msg = json!({
            "jsonrpc": "2.0",
            "id": 1000,
            "method": "workspace/applyEdit",
            "params": {"edit": {}},
        });
        let Incoming::Request { id, method, params } = Incoming::from(msg) else {
            panic!("id + method must classify as a request, not a response");
        };
        assert_eq!(id, RequestId::Number(1000));
        assert_eq!(method, "workspace/applyEdit");
        assert_eq!(params, json!({"edit": {}}));
    }

    #[test]
    fn response_keeps_the_whole_envelope() {
        let Incoming::Response { id, body } =
            Incoming::from(json!({"jsonrpc": "2.0", "id": 7, "result": {"ok": true}}))
        else {
            panic!("id without method is a response");
        };
        assert_eq!(id, RequestId::Number(7));
        assert_eq!(body["result"]["ok"], true);
    }

    #[test]
    fn notification_has_no_id() {
        let Incoming::Notification { method, .. } =
            Incoming::from(json!({"method": "window/logMessage", "params": {}}))
        else {
            panic!("method without id is a notification");
        };
        assert_eq!(method, "window/logMessage");
    }

    #[test]
    fn neither_id_nor_method_is_invalid() {
        assert!(matches!(
            Incoming::from(json!({"jsonrpc": "2.0"})),
            Incoming::Invalid
        ));
    }

    #[test]
    fn string_ids_survive_classification_and_replay() {
        let Incoming::Request { id, .. } = Incoming::from(json!({
            "id": "req-1", "method": "client/registerCapability", "params": {},
        })) else {
            panic!("a string id is still an id");
        };
        assert_eq!(id, RequestId::String("req-1".to_string()));
        assert_eq!(
            JsonRpcReply::from((&id, Value::Null)).0["id"],
            json!("req-1")
        );
    }

    #[test]
    fn stringified_numeric_id_still_correlates() {
        assert_eq!(i64::try_from(&RequestId::String("7".to_string())), Ok(7));
        assert_eq!(i64::try_from(&RequestId::Number(7)), Ok(7));
        assert_eq!(
            i64::try_from(&RequestId::String("req-1".to_string())),
            Err(())
        );
    }

    #[test]
    fn error_replies_carry_the_code_and_no_result() {
        let reply = JsonRpcReply::from((&RequestId::Number(3), ErrorCode::MethodNotFound)).0;
        assert_eq!(reply["id"], 3);
        assert_eq!(reply["error"]["code"], -32601);
        assert!(reply.get("result").is_none());
    }
}

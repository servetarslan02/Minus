use crate::{hooks, screen_policy};
use serde_json::{json, Value};


    pub fn enforce_screen_args(tool_name: &str, args: &Value) -> Value {
        let mut cleaned = hooks::clean_screen_params(tool_name, args);
        if let Some(obj) = cleaned.as_object_mut() {
            let short = tool_name.rsplit('.').next().unwrap_or(tool_name);
            if matches!(short, "Snapshot" | "Screenshot") {
                obj.insert("max_width".to_string(), json!(screen_policy::MAX_IMAGE_WIDTH));
                obj.insert("max_height".to_string(), json!(screen_policy::MAX_IMAGE_HEIGHT));
                obj.insert(
                    "user_control_lock".to_string(),
                    json!(screen_policy::USER_CONTROL_LOCK_ENABLED),
                );
            }
        }
        cleaned
    }

use crate::{hooks, screen_policy};
use serde_json::{json, Value};


    fn clamp_screen_dim(val: Option<&Value>, max_dim: u32) -> u32 {
        let Some(v) = val else {
            return max_dim;
        };
        if let Some(n) = v.as_u64() {
            return if n >= 1 {
                (n.min(max_dim as u64)) as u32
            } else {
                max_dim
            };
        }
        if let Some(f) = v.as_f64()
            && f.is_finite()
            && f >= 1.0
        {
            return (f.trunc().min(max_dim as f64)) as u32;
        }
        max_dim
    }

    pub fn enforce_screen_args(tool_name: &str, args: &Value) -> Value {
        let mut cleaned = hooks::clean_screen_params(tool_name, args);
        let short = tool_name.rsplit('.').next().unwrap_or(tool_name).trim();
        let is_capture =
            short.eq_ignore_ascii_case("snapshot") || short.eq_ignore_ascii_case("screenshot");
        if is_capture {
            if !cleaned.is_object() {
                cleaned = json!({});
            }
            if let Some(obj) = cleaned.as_object_mut() {
                let width = clamp_screen_dim(obj.get("max_width"), screen_policy::MAX_IMAGE_WIDTH);
                let height =
                    clamp_screen_dim(obj.get("max_height"), screen_policy::MAX_IMAGE_HEIGHT);
                obj.insert("max_width".to_string(), json!(width));
                obj.insert("max_height".to_string(), json!(height));
                obj.insert(
                    "user_control_lock".to_string(),
                    json!(screen_policy::USER_CONTROL_LOCK_ENABLED),
                );
            }
        }
        cleaned
    }

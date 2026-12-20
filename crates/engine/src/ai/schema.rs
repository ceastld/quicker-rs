//! 明确支持可本地校验的 JSON Schema 子集。拒绝引用，模型输入仅来自当前动作。
use super::{Error, Result, Value, invalid};
use serde_json::json;

pub(super) fn format(name: &str, schema: Value) -> Value {
    json!({"type":"json_schema","json_schema":{"name":name,"schema":schema,"strict":true}})
}

pub(super) fn check(root: &Value) -> Result<()> {
    if root["type"] != "object" {
        return Err(invalid("JSON Schema 根节点必须为 object"));
    }
    check_node(root, 0)
}

fn check_node(schema: &Value, depth: usize) -> Result<()> {
    if depth > 16 {
        return Err(Error::new("LIMIT", "JSON Schema 嵌套超过 16 层"));
    }
    let fields = schema
        .as_object()
        .ok_or_else(|| invalid("JSON Schema 节点需要对象"))?;
    for (key, value) in fields {
        match key.as_str() {
            "type" => {
                let valid = |v: &Value| {
                    matches!(
                        v.as_str(),
                        Some(
                            "object"
                                | "string"
                                | "integer"
                                | "boolean"
                                | "number"
                                | "array"
                                | "null"
                        )
                    )
                };
                if !valid(value)
                    && !value
                        .as_array()
                        .is_some_and(|a| !a.is_empty() && a.iter().all(valid))
                {
                    return Err(invalid("未知 JSON Schema 类型"));
                }
            }
            "title" | "description" if value.is_string() => {}
            "required"
                if value
                    .as_array()
                    .is_some_and(|a| a.iter().all(Value::is_string)) => {}
            "enum" if value.as_array().is_some_and(|a| !a.is_empty()) => {}
            "items" => check_node(value, depth + 1)?,
            "properties" => {
                for child in value
                    .as_object()
                    .ok_or_else(|| invalid("properties 必须为对象"))?
                    .values()
                {
                    check_node(child, depth + 1)?
                }
            }
            "additionalProperties" if value.is_boolean() => {}
            _ => {
                return Err(invalid(
                    "JSON Schema 仅支持类型、字段、数组项、必填、额外字段开关、枚举和说明",
                ));
            }
        }
    }
    Ok(())
}

fn matches_type(v: &Value, ty: &Value) -> bool {
    match ty.as_str() {
        Some("object") => v.is_object(),
        Some("string") => v.is_string(),
        Some("integer") => v.is_i64() || v.is_u64(),
        Some("boolean") => v.is_boolean(),
        Some("number") => v.is_number(),
        Some("array") => v.is_array(),
        Some("null") => v.is_null(),
        _ => false,
    }
}
pub(super) fn validate(value: &Value, schema: &Value) -> Result<()> {
    if let Some(ty) = schema.get("type")
        && !(matches_type(value, ty)
            || ty
                .as_array()
                .is_some_and(|types| types.iter().any(|t| matches_type(value, t))))
    {
        return Err(Error::step("模型返回的 JSON 类型与 Schema 不符"));
    }
    if let Some(variants) = schema["enum"].as_array()
        && !variants.contains(value)
    {
        return Err(Error::step("模型返回了枚举之外的值"));
    }
    if let Some(obj) = value.as_object() {
        if let Some(required) = schema["required"].as_array()
            && required
                .iter()
                .any(|k| !obj.contains_key(k.as_str().unwrap_or_default()))
        {
            return Err(Error::step("模型返回的 JSON 缺少必填字段"));
        }
        for (key, v) in obj {
            if let Some(child) = schema["properties"].get(key) {
                validate(v, child)?
            } else if schema["additionalProperties"] == false {
                return Err(Error::step("模型返回了未声明的字段"));
            }
        }
    }
    if let (Some(items), Some(children)) = (schema.get("items"), value.as_array()) {
        for child in children {
            validate(child, items)?
        }
    }
    Ok(())
}

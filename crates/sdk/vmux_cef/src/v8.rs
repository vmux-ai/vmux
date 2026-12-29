use cef::rc::ConvertParam;
use cef::{
    CefStringList, CefStringUserfreeUtf16, CefStringUtf16, ImplV8Value, V8Accessor, V8Interceptor,
    V8Propertyattribute, v8_value_create_array, v8_value_create_bool, v8_value_create_double,
    v8_value_create_int, v8_value_create_null, v8_value_create_object, v8_value_create_string,
};
use cef_dll_sys::_cef_string_utf16_t;

use accessor::V8DefaultAccessorBuilder;
use interceptor::V8DefaultInterceptorBuilder;

pub mod accessor;
pub mod interceptor;

const MAX_V8_JSON_DEPTH: usize = 32;

pub fn cef_string_into_string(value: CefStringUserfreeUtf16) -> String {
    let ptr: *mut _cef_string_utf16_t = value.into_raw();
    let out = CefStringUtf16::from(ptr).to_string();
    if !ptr.is_null() {
        unsafe {
            cef_dll_sys::cef_string_userfree_utf16_free(ptr);
        }
    }
    out
}

pub fn v8_value_to_json(v8: &cef::V8Value) -> Option<serde_json::Value> {
    v8_value_to_json_depth(v8, 0)
}

fn v8_value_to_json_depth(v8: &cef::V8Value, depth: usize) -> Option<serde_json::Value> {
    if depth >= MAX_V8_JSON_DEPTH {
        return Some(serde_json::Value::Null);
    }
    if v8.is_bool().is_positive() {
        Some(serde_json::Value::Bool(v8.bool_value().is_positive()))
    } else if v8.is_int().is_positive() {
        Some(serde_json::Value::Number(serde_json::Number::from(
            v8.int_value(),
        )))
    } else if v8.is_double().is_positive() {
        Some(
            serde_json::Number::from_f64(v8.double_value())
                .map(serde_json::Value::Number)
                .unwrap_or(serde_json::Value::Null),
        )
    } else if v8.is_string().is_positive() {
        Some(serde_json::Value::String(cef_string_into_string(
            v8.string_value(),
        )))
    } else if v8.is_null().is_positive() || v8.is_undefined().is_positive() {
        Some(serde_json::Value::Null)
    } else if v8.is_array().is_positive() {
        let mut array = Vec::new();
        let mut keys = CefStringList::new();
        v8.keys(Some(&mut keys));
        for key in keys.into_iter() {
            if let Some(v) = v8.value_bykey(Some(&key.as_str().into()))
                && let Some(serialized) = v8_value_to_json_depth(&v, depth + 1)
            {
                array.push(serialized);
            }
        }
        Some(serde_json::Value::Array(array))
    } else if v8.is_object().is_positive() {
        let mut object = serde_json::Map::new();
        let mut keys = CefStringList::new();
        v8.keys(Some(&mut keys));
        for key in keys.into_iter() {
            if let Some(v) = v8.value_bykey(Some(&key.as_str().into()))
                && let Some(serialized) = v8_value_to_json_depth(&v, depth + 1)
            {
                object.insert(key, serialized);
            }
        }
        Some(serde_json::Value::Object(object))
    } else {
        None
    }
}

pub fn json_to_v8(v: serde_json::Value) -> Option<cef::V8Value> {
    match v {
        serde_json::Value::Null => v8_value_create_null(),
        serde_json::Value::Bool(b) => v8_value_create_bool(b as _),
        serde_json::Value::Number(n) => {
            if let Some(int_val) = n.as_i64().and_then(|v| i32::try_from(v).ok()) {
                v8_value_create_int(int_val)
            } else {
                v8_value_create_double(n.as_f64()?)
            }
        }
        serde_json::Value::String(s) => v8_value_create_string(Some(&s.as_str().into())),
        serde_json::Value::Array(arr) => {
            let v8_array = v8_value_create_array(arr.len() as _)?;
            for (i, item) in arr.into_iter().enumerate() {
                v8_array.set_value_byindex(i as _, json_to_v8(item).as_mut());
            }
            Some(v8_array)
        }
        serde_json::Value::Object(obj) => {
            let v8_object = v8_value_create_object(
                Some(&mut V8Accessor::from(V8DefaultAccessorBuilder::default())),
                Some(&mut V8Interceptor::from(
                    V8DefaultInterceptorBuilder::default(),
                )),
            )?;
            for (key, value) in obj {
                v8_object.set_value_bykey(
                    Some(&key.as_str().into()),
                    json_to_v8(value).as_mut(),
                    V8Propertyattribute::default(),
                );
            }
            Some(v8_object)
        }
    }
}

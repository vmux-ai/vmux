use super::AppSettings;

pub(super) struct AppSettingsPath<'a>(#[allow(dead_code)] pub(super) &'a AppSettings);

impl AppSettingsPath<'_> {
    pub(super) fn set_at_path(
        root: &mut serde_json::Value,
        path: &str,
        value: serde_json::Value,
    ) -> Result<(), String> {
        if path.is_empty() {
            return Err("empty settings path".to_string());
        }
        let steps = super::persistence::AppSettingsPathParser::parse_path_steps(path)?;
        let (last, parents) = steps
            .split_last()
            .ok_or_else(|| "empty settings path".to_string())?;
        let mut cursor = root;
        let mut walked = String::new();
        for (field, index) in parents {
            Self::append_step(&mut walked, field.as_deref(), *index);
            cursor = Self::descend_step(cursor, field.as_deref(), *index, &walked)?;
        }
        Self::append_step(&mut walked, last.0.as_deref(), last.1);
        Self::assign_step(cursor, last.0.as_deref(), last.1, &walked, value)
    }

    fn append_step(walked: &mut String, field: Option<&str>, index: Option<usize>) {
        if let Some(name) = field {
            if !walked.is_empty() {
                walked.push('.');
            }
            walked.push_str(name);
        } else if let Some(i) = index {
            walked.push_str(&format!("[{i}]"));
        }
    }

    fn descend_step<'a>(
        cursor: &'a mut serde_json::Value,
        field: Option<&str>,
        index: Option<usize>,
        walked: &str,
    ) -> Result<&'a mut serde_json::Value, String> {
        if let Some(name) = field {
            cursor
                .get_mut(name)
                .ok_or_else(|| format!("unknown setting path: {walked}"))
        } else if let Some(i) = index {
            cursor
                .get_mut(i)
                .ok_or_else(|| format!("unknown setting path: {walked}"))
        } else {
            Err(format!("unknown setting path: {walked}"))
        }
    }

    fn assign_step(
        cursor: &mut serde_json::Value,
        field: Option<&str>,
        index: Option<usize>,
        walked: &str,
        value: serde_json::Value,
    ) -> Result<(), String> {
        if let Some(name) = field {
            let map = cursor
                .as_object_mut()
                .ok_or_else(|| format!("cannot index field on non-object at {walked}"))?;
            if !map.contains_key(name) {
                return Err(format!("unknown setting path: {walked}"));
            }
            map.insert(name.to_string(), value);
            Ok(())
        } else if let Some(i) = index {
            let arr = cursor
                .as_array_mut()
                .ok_or_else(|| format!("cannot index by [{i}] on non-array at {walked}"))?;
            if i >= arr.len() {
                return Err(format!("unknown setting path: {walked}"));
            }
            arr[i] = value;
            Ok(())
        } else {
            Err(format!("unknown setting path: {walked}"))
        }
    }
}

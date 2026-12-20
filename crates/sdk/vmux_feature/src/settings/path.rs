use serde_json::Value;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SettingsPathStep {
    Field(String),
    Index(usize),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SettingsPath(pub Vec<SettingsPathStep>);

impl TryFrom<&str> for SettingsPath {
    type Error = String;

    fn try_from(path: &str) -> Result<Self, Self::Error> {
        if path.is_empty() {
            return Err("empty settings path".to_string());
        }
        let mut out = Vec::new();
        for raw in path.split('.') {
            if raw.is_empty() {
                return Err(format!("empty segment in path: {path}"));
            }
            let (name, mut rest) = match raw.find('[') {
                Some(open) => raw.split_at_checked(open).unwrap_or((raw, "")),
                None => (raw, ""),
            };
            if name.is_empty() {
                return Err(format!("missing field name before '[' in {raw}"));
            }
            out.push(SettingsPathStep::Field(name.to_string()));
            while !rest.is_empty() {
                let Some(after_open) = rest.strip_prefix('[') else {
                    return Err(format!("unexpected text after ']' in {raw}: {rest}"));
                };
                let (idx_str, after_close) = after_open
                    .split_once(']')
                    .ok_or_else(|| format!("unclosed '[' in {raw}"))?;
                let idx: usize = idx_str
                    .parse()
                    .map_err(|_| format!("non-integer index '[{idx_str}]' in {raw}"))?;
                out.push(SettingsPathStep::Index(idx));
                rest = after_close;
            }
        }
        Ok(Self(out))
    }
}

impl SettingsPath {
    pub fn top_key(&self) -> Option<&str> {
        match self.0.first() {
            Some(SettingsPathStep::Field(name)) => Some(name.as_str()),
            _ => None,
        }
    }

    pub fn get<'a>(&self, root: &'a Value) -> Option<&'a Value> {
        let mut cursor = root;
        for step in &self.0 {
            cursor = match step {
                SettingsPathStep::Field(name) => cursor.get(name)?,
                SettingsPathStep::Index(idx) => cursor.get(*idx)?,
            };
        }
        Some(cursor)
    }

    pub fn set(&self, root: &mut Value, value: Value) -> Result<(), String> {
        let (last, parents) = self
            .0
            .split_last()
            .ok_or_else(|| "empty settings path".to_string())?;
        let mut cursor = root;
        let mut walked = String::new();
        for step in parents {
            match step {
                SettingsPathStep::Field(name) => {
                    if !walked.is_empty() {
                        walked.push('.');
                    }
                    walked.push_str(name);
                    cursor = cursor
                        .get_mut(name)
                        .ok_or_else(|| format!("unknown setting path: {walked}"))?;
                }
                SettingsPathStep::Index(idx) => {
                    walked.push_str(&format!("[{idx}]"));
                    cursor = cursor
                        .get_mut(*idx)
                        .ok_or_else(|| format!("unknown setting path: {walked}"))?;
                }
            }
        }
        match last {
            SettingsPathStep::Field(name) => {
                if !walked.is_empty() {
                    walked.push('.');
                }
                walked.push_str(name);
                let map = cursor
                    .as_object_mut()
                    .ok_or_else(|| format!("cannot index field on non-object at {walked}"))?;
                if !map.contains_key(name) {
                    return Err(format!("unknown setting path: {walked}"));
                }
                map.insert(name.clone(), value);
                Ok(())
            }
            SettingsPathStep::Index(idx) => {
                walked.push_str(&format!("[{idx}]"));
                let arr = cursor
                    .as_array_mut()
                    .ok_or_else(|| format!("cannot index by [{idx}] on non-array at {walked}"))?;
                if *idx >= arr.len() {
                    return Err(format!("unknown setting path: {walked}"));
                }
                arr[*idx] = value;
                Ok(())
            }
        }
    }
}

use std::collections::BTreeMap;
use toml::Value;

pub(super) trait Decode: Sized {
    fn decode(value: &Value, path: &str, errors: &mut Vec<String>) -> Option<Self>;
}

fn expected<T>(value: &Value, path: &str, errors: &mut Vec<String>, kind: &str) -> Option<T> {
    errors.push(format!(
        "{path}: expected {kind}, found {}",
        value.type_str()
    ));
    None
}

pub(super) fn child(path: &str, key: &str) -> String {
    let key = if !key.is_empty()
        && key
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
    {
        key.to_owned()
    } else {
        format!("{key:?}")
    };
    if path.is_empty() {
        key
    } else {
        format!("{path}.{key}")
    }
}

pub(super) struct Fields<'a> {
    table: &'a toml::Table,
    path: &'a str,
}
impl<'a> Fields<'a> {
    pub(super) fn new(value: &'a Value, path: &'a str, errors: &mut Vec<String>) -> Option<Self> {
        value
            .as_table()
            .map(|table| Self { table, path })
            .or_else(|| expected(value, path, errors, "a table"))
    }
    pub(super) fn check_names(&self, allowed: &[&str], errors: &mut Vec<String>) {
        for key in self.table.keys().filter(|k| !allowed.contains(&k.as_str())) {
            errors.push(format!(
                "{}: unknown field; allowed fields: {}",
                child(self.path, key),
                allowed.join(", ")
            ));
        }
    }
    pub(super) fn read<T: Decode>(
        &self,
        key: &str,
        required: bool,
        errors: &mut Vec<String>,
    ) -> Option<T> {
        let path = child(self.path, key);
        match self.table.get(key) {
            Some(v) => T::decode(v, &path, errors),
            None => {
                if required {
                    errors.push(format!("{path}: required field is missing"));
                }
                None
            }
        }
    }
}

macro_rules! scalar {
    ($ty:ty,$name:literal,$convert:expr) => {
        impl Decode for $ty {
            fn decode(v: &Value, path: &str, errors: &mut Vec<String>) -> Option<Self> {
                ($convert)(v).or_else(|| expected(v, path, errors, $name))
            }
        }
    };
}
scalar!(String, "a string", |v: &Value| v
    .as_str()
    .map(str::to_owned));
scalar!(bool, "true or false", Value::as_bool);
scalar!(f64, "a number", |v: &Value| v
    .as_float()
    .or_else(|| v.as_integer().map(|n| n as f64)));
scalar!(u8, "an integer in 0..255", |v: &Value| v
    .as_integer()
    .and_then(|n| u8::try_from(n).ok()));
scalar!(usize, "a nonnegative integer", |v: &Value| v
    .as_integer()
    .and_then(|n| usize::try_from(n).ok()));

impl<T: Decode> Decode for Option<T> {
    fn decode(v: &Value, path: &str, errors: &mut Vec<String>) -> Option<Self> {
        Some(T::decode(v, path, errors))
    }
}
impl<T: Decode> Decode for BTreeMap<String, T> {
    fn decode(v: &Value, path: &str, errors: &mut Vec<String>) -> Option<Self> {
        let Some(table) = v.as_table() else {
            return expected(v, path, errors, "a table keyed by name");
        };
        Some(
            table
                .iter()
                .filter_map(|(k, v)| {
                    T::decode(v, &child(path, k), errors).map(|item| (k.clone(), item))
                })
                .collect(),
        )
    }
}
impl<T: Decode + Default> Decode for [T; 2] {
    fn decode(v: &Value, path: &str, errors: &mut Vec<String>) -> Option<Self> {
        let Some(items) = v.as_array() else {
            return expected(v, path, errors, "a pair [a, b]");
        };
        if items.len() != 2 {
            errors.push(format!(
                "{path}: expected two entries, found {}",
                items.len()
            ));
        }
        Some(std::array::from_fn(|i| {
            items
                .get(i)
                .and_then(|x| T::decode(x, &format!("{path}[{i}]"), errors))
                .unwrap_or_default()
        }))
    }
}
impl<T: Decode + Default> Decode for Vec<T> {
    fn decode(v: &Value, path: &str, errors: &mut Vec<String>) -> Option<Self> {
        let Some(items) = v.as_array() else {
            return expected(v, path, errors, "an array");
        };
        Some(
            items
                .iter()
                .enumerate()
                .map(|(i, x)| T::decode(x, &format!("{path}[{i}]"), errors).unwrap_or_default())
                .collect(),
        )
    }
}

impl Decode for (f64, super::Setting) {
    fn decode(v: &Value, path: &str, errors: &mut Vec<String>) -> Option<Self> {
        let Some(pair) = v.as_array().filter(|a| a.len() == 2) else {
            return expected(v, path, errors, "a pair [beat, value]");
        };
        let beat = f64::decode(&pair[0], &format!("{path}[0]"), errors);
        let setting = super::Setting::decode(&pair[1], &format!("{path}[1]"), errors);
        beat.zip(setting)
    }
}

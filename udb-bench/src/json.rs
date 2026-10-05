//! Minimal JSON writer.
//!
//! The fork's own rule is no `serde_json` in new fork-only code unless it is unavoidable, and the
//! result schema is a handful of flat records, so this builds the document directly rather than
//! deriving it from `Serialize`.

use std::fmt::Write;

#[derive(Clone, Debug)]
pub enum Json {
	Null,
	Bool(bool),
	Num(f64),
	Int(i64),
	Str(String),
	Arr(Vec<Json>),
	Obj(Vec<(String, Json)>),
}

impl Json {
	pub fn str(value: impl Into<String>) -> Self {
		Json::Str(value.into())
	}

	pub fn opt_int(value: Option<i64>) -> Self {
		match value {
			Some(value) => Json::Int(value),
			None => Json::Null,
		}
	}

	pub fn opt_str(value: Option<impl Into<String>>) -> Self {
		match value {
			Some(value) => Json::Str(value.into()),
			None => Json::Null,
		}
	}

	pub fn render(&self) -> String {
		let mut out = String::new();
		self.write_into(&mut out);
		out
	}

	fn write_into(&self, out: &mut String) {
		match self {
			Json::Null => out.push_str("null"),
			Json::Bool(value) => {
				let _ = write!(out, "{value}");
			}
			Json::Int(value) => {
				let _ = write!(out, "{value}");
			}
			Json::Num(value) => {
				if value.is_finite() {
					let _ = write!(out, "{value}");
				} else {
					// JSON has no NaN/Infinity; a missing measurement is reported as null rather
					// than silently becoming 0.
					out.push_str("null");
				}
			}
			Json::Str(value) => {
				out.push('"');
				for ch in value.chars() {
					match ch {
						'"' => out.push_str("\\\""),
						'\\' => out.push_str("\\\\"),
						'\n' => out.push_str("\\n"),
						'\r' => out.push_str("\\r"),
						'\t' => out.push_str("\\t"),
						ch if (ch as u32) < 0x20 => {
							let _ = write!(out, "\\u{:04x}", ch as u32);
						}
						ch => out.push(ch),
					}
				}
				out.push('"');
			}
			Json::Arr(items) => {
				out.push('[');
				for (idx, item) in items.iter().enumerate() {
					if idx > 0 {
						out.push(',');
					}
					item.write_into(out);
				}
				out.push(']');
			}
			Json::Obj(fields) => {
				out.push('{');
				for (idx, (key, value)) in fields.iter().enumerate() {
					if idx > 0 {
						out.push(',');
					}
					Json::Str(key.clone()).write_into(out);
					out.push(':');
					value.write_into(out);
				}
				out.push('}');
			}
		}
	}
}
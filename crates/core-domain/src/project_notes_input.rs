use super::{ProjectDraft, ProjectStatus};
use std::collections::BTreeMap;

enum Value {
    Text(String),
    Array(Vec<Value>),
    Object(BTreeMap<String, Value>),
    Number(String),
    Null,
}

// Only JSON values used in the import contract are accepted.
struct Reader<'a> {
    rest: &'a str,
    project: usize,
    field: String,
}
impl Reader<'_> {
    fn token(&mut self, token: &str) -> bool {
        self.rest = self.rest.trim_start_matches([' ', '\t', '\r', '\n']);
        if let Some(rest) = self.rest.strip_prefix(token) {
            self.rest = rest;
            true
        } else {
            false
        }
    }
    fn ch(&mut self) -> Result<char, String> {
        let c = self.rest.chars().next().ok_or("unexpected end of input")?;
        self.rest = &self.rest[c.len_utf8()..];
        Ok(c)
    }
    fn hex(&mut self) -> Result<u16, String> {
        let part = self.rest.get(..4).ok_or("bad unicode escape")?;
        if !part.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("bad unicode escape".into());
        }
        let n = u16::from_str_radix(part, 16).map_err(|_| "bad unicode escape")?;
        self.rest = &self.rest[4..];
        Ok(n)
    }
    fn string(&mut self) -> Result<String, String> {
        if !self.token("\"") {
            return Err("expected quoted string".into());
        }
        let mut text = String::new();
        loop {
            let c = match self.ch()? {
                '"' => return Ok(text),
                '\\' => match self.ch()? {
                    c @ ('"' | '\\' | '/') => c,
                    'b' => '\x08',
                    'f' => '\x0c',
                    'n' => '\n',
                    'r' => '\r',
                    't' => '\t',
                    'u' => {
                        let n = self.hex()?;
                        let point = if (0xd800..=0xdbff).contains(&n) {
                            self.rest = self
                                .rest
                                .strip_prefix("\\u")
                                .ok_or("missing low surrogate")?;
                            let low = self.hex()?;
                            if !(0xdc00..=0xdfff).contains(&low) {
                                return Err("invalid low surrogate".into());
                            }
                            0x10000 + (u32::from(n - 0xd800) << 10) + u32::from(low - 0xdc00)
                        } else {
                            u32::from(n)
                        };
                        char::from_u32(point).ok_or("invalid unicode scalar")?
                    }
                    _ => return Err("invalid escape".into()),
                },
                c if c < ' ' => return Err("unescaped control character".into()),
                c => c,
            };
            text.push(c);
        }
    }
    fn value(&mut self, depth: usize) -> Result<Value, String> {
        if depth > 12 {
            return Err("JSON nesting exceeds limit".into());
        }
        if self.token("{") {
            let mut fields = BTreeMap::new();
            if !self.token("}") {
                loop {
                    let key = self.string()?;
                    self.field = key.clone();
                    if !self.token(":") {
                        return Err("expected colon".into());
                    }
                    if fields.insert(key, self.value(depth + 1)?).is_some() {
                        return Err("duplicate field".into());
                    }
                    if self.token("}") {
                        break;
                    }
                    if !self.token(",") {
                        return Err("expected comma".into());
                    }
                }
            }
            Ok(Value::Object(fields))
        } else if self.token("[") {
            let projects = depth == 0 || self.field == "projects";
            let mut values = Vec::new();
            if !self.token("]") {
                loop {
                    if projects {
                        self.project = values.len() + 1;
                        self.field = "projects".into();
                    }
                    values.push(self.value(depth + 1)?);
                    if self.token("]") {
                        break;
                    }
                    if !self.token(",") {
                        return Err("expected comma".into());
                    }
                }
            }
            Ok(Value::Array(values))
        } else if self.rest.starts_with('"') {
            Ok(Value::Text(self.string()?))
        } else if self.token("null") {
            Ok(Value::Null)
        } else {
            let len = self.rest.bytes().take_while(u8::is_ascii_digit).count();
            let (n, rest) = self.rest.split_at(len);
            if n.is_empty() || n.len() > 1 && n.starts_with('0') {
                return Err("expected string, object, array or unsigned integer".into());
            }
            self.rest = rest;
            Ok(Value::Number(n.into()))
        }
    }
}
fn lines(value: &str) -> Vec<String> {
    value
        .lines()
        .filter(|s| !s.trim().is_empty())
        .map(|s| bullet(s.trim()).trim().into())
        .collect()
}
fn bullet(s: &str) -> &str {
    for prefix in ["- ", "• "] {
        if let Some(v) = s.strip_prefix(prefix) {
            return v;
        }
    }
    let n = s.bytes().take_while(u8::is_ascii_digit).count();
    if n > 0 {
        let tail = &s[n..];
        if let Some(v) = tail.strip_prefix(". ").or_else(|| tail.strip_prefix('、')) {
            return v.trim_start();
        }
    }
    s
}
fn field(k: &str) -> Option<&'static str> {
    Some(
        match k
            .trim()
            .trim_matches('*')
            .trim()
            .to_ascii_lowercase()
            .as_str()
        {
            "name" | "project" | "title" | "项目" | "项目名" => "name",
            "state" | "status" | "状态" => "status",
            "percent" | "progress" | "进度" => "progress",
            "current" | "current_summary" | "summary" | "当前进展" | "当前状态" | "进展" => {
                "current"
            }
            "next" | "next_steps" | "nextsteps" | "下一步" | "下步" | "下一步推进" => {
                "next"
            }
            "note" | "blocker" | "remark" | "备注" | "阻塞" | "卡点" => "note",
            _ => return None,
        },
    )
}
fn draft(fields: BTreeMap<String, Value>) -> Result<ProjectDraft, String> {
    let mut d = ProjectDraft::default();
    let mut seen = std::collections::HashSet::new();
    for (key, v) in fields {
        let k = field(&key).ok_or_else(|| format!("{key}: unknown field"))?;
        if !seen.insert(k) {
            return Err(format!("{k}: duplicate field"));
        }
        let s = match v {
            Value::Text(s) => s,
            Value::Number(s) if k == "progress" => s,
            Value::Null if matches!(k, "progress" | "note") => continue,
            Value::Array(items) if k == "next" => {
                for item in items {
                    let Value::Text(step) = item else {
                        return Err("next: expected strings".into());
                    };
                    d.next_steps.push(step.trim().into());
                }
                continue;
            }
            _ => return Err(format!("{k}: invalid field type")),
        };
        let s = s.trim();
        match k {
            "name" => d.name = s.into(),
            "status" => d.status = ProjectStatus::parse(s).ok_or("status: unknown state")?,
            "progress" if !s.is_empty() => {
                let n = s.strip_suffix('%').unwrap_or(s);
                if !n.bytes().all(|b| b.is_ascii_digit()) {
                    return Err("progress: expected integer 0–100".into());
                }
                d.progress = Some(n.parse().map_err(|_| "progress: expected integer 0–100")?);
            }
            "current" => d.current_summary = s.into(),
            "next" => d.next_steps = lines(s),
            "note" if !s.is_empty() => d.note = Some(s.into()),
            _ => (),
        }
    }
    d.validate()?;
    Ok(d)
}
fn json(raw: &str) -> Result<Vec<ProjectDraft>, String> {
    let mut r = Reader {
        rest: raw,
        project: 1,
        field: "projects".into(),
    };
    let value = r
        .value(0)
        .map_err(|e| format!("project {} {}: {e}", r.project, r.field))?;
    if !r.rest.trim().is_empty() {
        return Err(format!("project {}: projects: trailing JSON", r.project));
    }
    let values = match value {
        Value::Object(mut o) if o.contains_key("projects") => match o.remove("projects") {
            Some(Value::Array(list)) if o.is_empty() => list,
            _ => return Err("project 1: projects: expected array wrapper".into()),
        },
        Value::Array(list) => list,
        v => vec![v],
    };
    values
        .into_iter()
        .enumerate()
        .map(|(i, v)| {
            let Value::Object(o) = v else {
                return Err(format!("project {}: expected object", i + 1));
            };
            draft(o).map_err(|e| format!("project {}: {e}", i + 1))
        })
        .collect()
}
fn markdown(raw: &str) -> Result<Vec<ProjectDraft>, String> {
    let mut projects = Vec::new();
    let mut fields = BTreeMap::<String, String>::new();
    let mut last = "";
    let mut heading_only = false;
    let flush = |fields: &mut BTreeMap<String, String>,
                 projects: &mut Vec<ProjectDraft>|
     -> Result<(), String> {
        if !fields.is_empty() {
            let values = std::mem::take(fields)
                .into_iter()
                .map(|(k, v)| (k, Value::Text(v)))
                .collect();
            projects
                .push(draft(values).map_err(|e| format!("project {}: {e}", projects.len() + 1))?);
        }
        Ok(())
    };
    for line in raw.lines().map(str::trim).filter(|s| !s.is_empty()) {
        let heading = line.strip_prefix("## ").or_else(|| line.strip_prefix("# "));
        if line == "---" || heading.is_some() {
            flush(&mut fields, &mut projects)?;
            heading_only = heading.is_some();
            if let Some(name) = heading {
                fields.insert("name".into(), name.trim().into());
            }
            last = "";
            continue;
        }
        let pair = bullet(line)
            .split_once([':', '：'])
            .and_then(|(k, v)| field(k).map(|f| (f, v)));
        if let Some((k, v)) = pair {
            if k == "name" && fields.contains_key("name") && !heading_only {
                flush(&mut fields, &mut projects)?;
            }
            heading_only = false;
            fields.insert(k.into(), v.trim_start_matches("**").trim().into());
            last = k;
        } else if matches!(last, "next" | "current") {
            let text = fields.get_mut(last).unwrap();
            text.push('\n');
            text.push_str(line);
        } else {
            return Err(format!(
                "project {}: expected field name",
                projects.len() + 1
            ));
        }
    }
    flush(&mut fields, &mut projects)?;
    Ok(projects)
}
pub fn parse_project_notes_input(raw: &str) -> Result<Vec<ProjectDraft>, String> {
    if raw.len() > 65536 {
        return Err("input exceeds 64 KiB".into());
    }
    let normalized = raw.trim_start_matches('\u{feff}').replace("\r\n", "\n");
    let mut body = normalized.trim();
    if let Some((head, rest)) = body.split_once('\n') {
        if matches!(head.trim(), "```" | "```markdown" | "```json") {
            body = rest
                .strip_suffix("\n```")
                .ok_or("unterminated code fence")?
                .trim();
        }
    }
    let projects = if body.starts_with(['{', '[']) {
        json(body)?
    } else {
        markdown(body)?
    };
    if projects.is_empty() {
        return Err("projects: empty input".into());
    }
    Ok(projects)
}

//! CI workflow auditing: presence, triggers, steps and branch filters.

use std::fs;
use std::path::{Path, PathBuf};

use serde_yaml::Value;

use crate::checks::git_hook;
use crate::report::{Severity, Violation};

pub struct Workflow {
    pub rel: String,
    pub raw: String,
    pub doc: Option<Value>,
}

pub fn workflow_files(root: &Path) -> Vec<PathBuf> {
    let dir = root.join(".github").join("workflows");
    let mut files = Vec::new();
    if let Ok(entries) = fs::read_dir(&dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let extension = path.extension().and_then(|value| value.to_str());
            if matches!(extension, Some("yml") | Some("yaml")) {
                files.push(path);
            }
        }
    }
    files.sort();
    files
}

pub fn load_workflows(root: &Path) -> Vec<Workflow> {
    workflow_files(root)
        .into_iter()
        .map(|path| {
            let raw = fs::read_to_string(&path).unwrap_or_default();
            let doc = serde_yaml::from_str::<Value>(&raw).ok();
            let rel = path
                .strip_prefix(root)
                .unwrap_or(&path)
                .display()
                .to_string();
            Workflow { rel, raw, doc }
        })
        .collect()
}

pub fn check_ci_present(root: &Path) -> Vec<Violation> {
    let workflows = load_workflows(root);
    if workflows.is_empty() {
        return vec![Violation::new(
            "ci",
            Severity::Error,
            "Missing CI configuration: no workflow files in .github/workflows/",
        )];
    }

    let mut violations = Vec::new();
    for workflow in &workflows {
        if workflow.doc.is_none() {
            violations.push(
                Violation::new("ci", Severity::Error, "Invalid YAML workflow file")
                    .with_file(workflow.rel.clone()),
            );
        }
    }
    violations
}

pub fn check_triggers(root: &Path, required: &[String]) -> Vec<Violation> {
    let workflows = load_workflows(root);
    if workflows.is_empty() {
        return Vec::new();
    }

    let mut declared: Vec<String> = Vec::new();
    for workflow in &workflows {
        if let Some(doc) = &workflow.doc {
            declared.extend(workflow_triggers(doc));
        }
    }
    let declared: Vec<String> = declared
        .iter()
        .map(|value| value.to_ascii_lowercase())
        .collect();

    let fallback = workflows
        .first()
        .map(|workflow| workflow.rel.clone())
        .unwrap_or_default();

    let mut violations = Vec::new();
    for trigger in required {
        if !declared.contains(&trigger.to_ascii_lowercase()) {
            violations.push(
                Violation::new(
                    "ci_triggers",
                    Severity::Warn,
                    format!("Missing CI workflow trigger: \"{trigger}\""),
                )
                .with_file(fallback.clone()),
            );
        }
    }
    violations
}

pub fn check_steps(root: &Path, required: &[String]) -> Vec<Violation> {
    let workflows = load_workflows(root);
    if workflows.is_empty() {
        return Vec::new();
    }

    let mut steps: Vec<String> = Vec::new();
    for workflow in &workflows {
        if let Some(doc) = &workflow.doc {
            steps.extend(job_steps(doc));
        }
    }
    let haystack = steps.join("\n").to_ascii_lowercase();
    let fallback = workflows
        .first()
        .map(|workflow| workflow.rel.clone())
        .unwrap_or_default();

    let mut violations = Vec::new();
    for step in required {
        let needle = step.to_ascii_lowercase();
        if haystack.contains(&needle) {
            continue;
        }

        let mut commented: Option<(String, usize)> = None;
        for workflow in &workflows {
            for (index, line) in workflow.raw.lines().enumerate() {
                let trimmed = line.trim_start();
                if trimmed.starts_with('#') && trimmed.to_ascii_lowercase().contains(&needle) {
                    commented = Some((workflow.rel.clone(), index + 1));
                    break;
                }
            }
            if commented.is_some() {
                break;
            }
        }

        violations.push(match commented {
            Some((file, line)) => Violation::new(
                "ci_steps",
                Severity::Error,
                format!("Required CI step \"{step}\" is commented out"),
            )
            .with_file_line(file, line),
            None => Violation::new(
                "ci_steps",
                Severity::Error,
                format!("Missing required CI step: \"{step}\""),
            )
            .with_file(fallback.clone()),
        });
    }
    violations
}

/// Warn when a workflow filters on branches that no local ref contains.
pub fn check_branch_filters(root: &Path) -> Vec<Violation> {
    let workflows = load_workflows(root);
    if workflows.is_empty() {
        return Vec::new();
    }
    let Some(branches) = git_hook::local_branches(root) else {
        return Vec::new();
    };

    let mut violations = Vec::new();
    for workflow in &workflows {
        let Some(doc) = &workflow.doc else {
            continue;
        };
        for (trigger, patterns) in branch_filters(doc) {
            if patterns.is_empty() {
                continue;
            }
            let any_exists = patterns
                .iter()
                .any(|pattern| branches.iter().any(|branch| glob_match(pattern, branch)));
            if !any_exists {
                violations.push(
                    Violation::new(
                        "ci_branches",
                        Severity::Warn,
                        format!(
                            "CI workflow trigger \"{trigger}\" filters on branches that do not exist locally: {} (existing: {})",
                            patterns.join(", "),
                            branches.join(", ")
                        ),
                    )
                    .with_file(workflow.rel.clone()),
                );
            }
        }
    }
    violations
}

pub fn workflow_triggers(doc: &Value) -> Vec<String> {
    let Value::Mapping(mapping) = doc else {
        return Vec::new();
    };
    let Some(on) = on_key(mapping) else {
        return Vec::new();
    };

    let mut triggers = Vec::new();
    match on {
        Value::String(name) => triggers.push(name.clone()),
        Value::Sequence(sequence) => {
            for item in sequence {
                if let Some(name) = item.as_str() {
                    triggers.push(name.to_string());
                }
            }
        }
        Value::Mapping(mapping) => {
            for key in mapping.keys() {
                if let Some(name) = key.as_str() {
                    triggers.push(name.to_string());
                }
            }
        }
        _ => {}
    }
    triggers
}

fn branch_filters(doc: &Value) -> Vec<(String, Vec<String>)> {
    let mut filters = Vec::new();
    let Value::Mapping(mapping) = doc else {
        return filters;
    };
    let Some(Value::Mapping(on)) = on_key(mapping) else {
        return filters;
    };

    for (key, value) in on.iter() {
        let Some(trigger) = key.as_str() else {
            continue;
        };
        if trigger != "push" && trigger != "pull_request" {
            continue;
        }
        let Value::Mapping(config) = value else {
            continue;
        };
        if let Some(Value::Sequence(patterns)) = config
            .iter()
            .find(|(key, _)| key.as_str() == Some("branches"))
            .map(|(_, value)| value)
        {
            let list: Vec<String> = patterns
                .iter()
                .filter_map(|pattern| pattern.as_str().map(|value| value.to_string()))
                .collect();
            filters.push((trigger.to_string(), list));
        }
    }
    filters
}

fn on_key(mapping: &serde_yaml::Mapping) -> Option<&Value> {
    for (key, value) in mapping.iter() {
        let is_on = match key {
            Value::String(name) => name == "on",
            Value::Bool(flag) => *flag,
            _ => false,
        };
        if is_on {
            return Some(value);
        }
    }
    None
}

fn job_steps(doc: &Value) -> Vec<String> {
    let mut steps = Vec::new();
    let Some(Value::Mapping(jobs)) = get(doc, "jobs") else {
        return steps;
    };
    for (_, job) in jobs {
        let Some(Value::Sequence(list)) = get(job, "steps") else {
            continue;
        };
        for step in list {
            for key in ["run", "name", "uses"] {
                if let Some(Value::String(text)) = get(step, key) {
                    steps.push(text.clone());
                }
            }
        }
    }
    steps
}

fn get<'a>(value: &'a Value, key: &str) -> Option<&'a Value> {
    match value {
        Value::Mapping(mapping) => mapping
            .iter()
            .find(|(candidate, _)| candidate.as_str() == Some(key))
            .map(|(_, value)| value),
        _ => None,
    }
}

/// Minimal glob matcher for git branch patterns: `*`, `**` and `?`.
fn glob_match(pattern: &str, text: &str) -> bool {
    match_glob(pattern.as_bytes(), text.as_bytes())
}

fn match_glob(pattern: &[u8], text: &[u8]) -> bool {
    let Some(&head) = pattern.first() else {
        return text.is_empty();
    };
    match head {
        b'*' => {
            let rest = &pattern[1..];
            if rest.first() == Some(&b'*') {
                let rest = &rest[1..];
                (0..=text.len()).any(|index| match_glob(rest, &text[index..]))
            } else {
                for index in 0..=text.len() {
                    if match_glob(rest, &text[index..]) {
                        return true;
                    }
                    if text.get(index) == Some(&b'/') {
                        break;
                    }
                }
                false
            }
        }
        b'?' => !text.is_empty() && text[0] != b'/' && match_glob(&pattern[1..], &text[1..]),
        literal => !text.is_empty() && text[0] == literal && match_glob(&pattern[1..], &text[1..]),
    }
}

#[cfg(test)]
mod tests {
    use super::glob_match;

    #[test]
    fn branch_globs() {
        assert!(glob_match("main", "main"));
        assert!(glob_match("release/*", "release/1.0"));
        assert!(!glob_match("release/*", "release/1.0/hotfix"));
        assert!(glob_match("release/**", "release/1.0/hotfix"));
        assert!(glob_match("v?", "v1"));
        assert!(!glob_match("main", "master"));
    }
}

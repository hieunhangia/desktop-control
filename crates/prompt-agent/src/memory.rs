use agent_core::ToolDeclaration;
use serde_json::json;

pub const SAVE_NOTE_TOOL_NAME: &str = "save_note";
pub const FINISH_TASK_TOOL_NAME: &str = "finish_task";
pub const FAIL_TASK_TOOL_NAME: &str = "fail_task";

pub const MAX_NOTES: usize = 20;
pub const MAX_NOTE_CHARS: usize = 1000;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WorkingMemory {
    notes: Vec<String>,
}

impl WorkingMemory {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push(&mut self, note: &str) -> Result<usize, String> {
        let trimmed = note.trim();
        if trimmed.is_empty() {
            return Err("Note must not be empty.".to_string());
        }
        let char_len = trimmed.chars().count();
        if char_len > MAX_NOTE_CHARS {
            return Err(format!(
                "Note exceeds maximum length of {MAX_NOTE_CHARS} characters (got {char_len})."
            ));
        }
        if self.notes.len() >= MAX_NOTES {
            self.notes.remove(0);
        }
        self.notes.push(trimmed.to_string());
        Ok(self.notes.len())
    }

    pub fn notes(&self) -> &[String] {
        &self.notes
    }

    pub fn format_for_prompt(&self) -> Option<String> {
        if self.notes.is_empty() {
            return None;
        }
        let lines: Vec<String> = self
            .notes
            .iter()
            .enumerate()
            .map(|(i, note)| format!("{}. {note}", i + 1))
            .collect();
        Some(lines.join("\n"))
    }
}

pub fn meta_tool_declarations() -> Vec<ToolDeclaration> {
    vec![
        ToolDeclaration {
            name: SAVE_NOTE_TOOL_NAME.to_string(),
            description: "Save a short fact or intermediate value needed across screens into working memory.".to_string(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "note": {
                        "type": "string",
                        "description": "Concise fact or value to remember (max 1000 characters)."
                    }
                },
                "required": ["note"]
            }),
        },
        ToolDeclaration {
            name: FINISH_TASK_TOOL_NAME.to_string(),
            description: "Declare the task completed after verifying the final screen state.".to_string(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "summary": {
                        "type": "string",
                        "description": "Brief summary of what was accomplished and verified."
                    }
                },
                "required": ["summary"]
            }),
        },
        ToolDeclaration {
            name: FAIL_TASK_TOOL_NAME.to_string(),
            description: "Declare the task impossible or blocked after exhausting alternatives.".to_string(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "reason": {
                        "type": "string",
                        "description": "Clear explanation of why the task could not be completed."
                    }
                },
                "required": ["reason"]
            }),
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn working_memory_trims_validates_and_evicts_oldest() {
        let mut mem = WorkingMemory::new();
        assert_eq!(mem.format_for_prompt(), None);
        assert!(mem.push("   ").is_err());

        let too_long = "a".repeat(MAX_NOTE_CHARS + 1);
        assert!(mem.push(&too_long).is_err());
        assert!(mem.notes().is_empty());

        let exact_limit = "b".repeat(MAX_NOTE_CHARS);
        assert_eq!(mem.push(&exact_limit), Ok(1));

        let mut mem = WorkingMemory::new();
        for i in 0..(MAX_NOTES + 3) {
            let count = mem.push(&format!("  note {i}  ")).unwrap();
            assert!(count <= MAX_NOTES);
        }
        assert_eq!(mem.notes().len(), MAX_NOTES);
        assert_eq!(mem.notes()[0], "note 3");
        assert_eq!(mem.notes()[MAX_NOTES - 1], format!("note {}", MAX_NOTES + 2));

        let formatted = mem.format_for_prompt().unwrap();
        assert!(formatted.starts_with("1. note 3\n"));
        assert!(formatted.contains(&format!("{MAX_NOTES}. note {}", MAX_NOTES + 2)));
    }

    #[test]
    fn meta_tool_declarations_have_expected_names_and_required_fields() {
        let decls = meta_tool_declarations();
        let names: Vec<&str> = decls.iter().map(|d| d.name.as_str()).collect();
        assert_eq!(
            names,
            vec![
                SAVE_NOTE_TOOL_NAME,
                FINISH_TASK_TOOL_NAME,
                FAIL_TASK_TOOL_NAME
            ]
        );
        assert_eq!(decls[0].parameters["required"], json!(["note"]));
        assert_eq!(decls[1].parameters["required"], json!(["summary"]));
        assert_eq!(decls[2].parameters["required"], json!(["reason"]));
    }
}

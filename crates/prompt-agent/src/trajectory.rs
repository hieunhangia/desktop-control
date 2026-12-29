use llm_client::{ChatMessage, ImageAttachment, UserContentPart};
use serde_json::Value;

use crate::prompt::UI_CONTEXT_HEADER;

const OMITTED_SCREENSHOT_PLACEHOLDER: &str = "[Earlier screenshot omitted]";
const OMITTED_UI_CONTEXT_PLACEHOLDER: &str = "[Earlier UI context omitted]";
const OMITTED_UI_TREE_PLACEHOLDER: &str = "[Earlier ui_tree omitted]";

#[derive(Debug, Clone)]
pub struct TrajectoryHistory {
    messages: Vec<ChatMessage>,
    max_images: usize,
}

impl TrajectoryHistory {
    pub fn new(max_images: usize) -> Self {
        Self {
            messages: Vec::new(),
            max_images: max_images.max(1),
        }
    }

    pub fn push(&mut self, msg: ChatMessage) {
        self.messages.push(msg);
        self.prune_oldest_images();
        self.prune_stale_ui_contexts();
    }

    pub fn pop(&mut self) -> Option<ChatMessage> {
        self.messages.pop()
    }

    pub fn messages(&self) -> &[ChatMessage] {
        &self.messages
    }

    pub fn last_user_image(&self) -> Option<ImageAttachment> {
        for msg in self.messages.iter().rev() {
            if let ChatMessage::User { parts } = msg {
                for part in parts.iter().rev() {
                    if let UserContentPart::Image(img) = part {
                        return Some(img.clone());
                    }
                }
            }
        }
        None
    }

    pub fn replace_last_user_image(&mut self, img: ImageAttachment) -> bool {
        for msg in self.messages.iter_mut().rev() {
            if let ChatMessage::User { parts } = msg {
                for part in parts.iter_mut().rev() {
                    if let UserContentPart::Image(existing) = part {
                        *existing = img;
                        return true;
                    }
                }
            }
        }
        false
    }

    pub fn image_count(&self) -> usize {
        self.messages
            .iter()
            .filter_map(|msg| match msg {
                ChatMessage::User { parts } => Some(parts),
                _ => None,
            })
            .flatten()
            .filter(|part| matches!(part, UserContentPart::Image(_)))
            .count()
    }

    pub fn prune_oldest_images(&mut self) {
        let mut count = self.image_count();
        while count > self.max_images {
            let mut removed = false;
            for msg in &mut self.messages {
                if let ChatMessage::User { parts } = msg
                    && let Some(idx) = parts
                        .iter()
                        .position(|part| matches!(part, UserContentPart::Image(_)))
                {
                    parts.remove(idx);
                    if parts.is_empty() {
                        parts.push(UserContentPart::Text(
                            OMITTED_SCREENSHOT_PLACEHOLDER.to_string(),
                        ));
                    }
                    count -= 1;
                    removed = true;
                    break;
                }
            }
            if !removed {
                break;
            }
        }
    }

    pub fn prune_stale_ui_contexts(&mut self) {
        let mut newest_ui_ctx: Option<(usize, usize)> = None;
        let mut newest_tool_ui_tree: Option<usize> = None;

        for (msg_idx, msg) in self.messages.iter().enumerate() {
            match msg {
                ChatMessage::User { parts } => {
                    for (part_idx, part) in parts.iter().enumerate() {
                        if let UserContentPart::Text(text) = part
                            && text.starts_with(UI_CONTEXT_HEADER)
                        {
                            newest_ui_ctx = Some((msg_idx, part_idx));
                        }
                    }
                }
                ChatMessage::ToolResults { results } => {
                    if results
                        .iter()
                        .any(|r| r.response.as_object().is_some_and(|m| m.contains_key("ui_tree")))
                    {
                        newest_tool_ui_tree = Some(msg_idx);
                    }
                }
                ChatMessage::Assistant { .. } => {}
            }
        }

        let keep_tool_ui_tree_idx = match (newest_tool_ui_tree, newest_ui_ctx) {
            (Some(t_idx), Some((u_idx, _))) if u_idx > t_idx => None,
            (Some(t_idx), _) => Some(t_idx),
            (None, _) => None,
        };

        for (msg_idx, msg) in self.messages.iter_mut().enumerate() {
            match msg {
                ChatMessage::User { parts } => {
                    for (part_idx, part) in parts.iter_mut().enumerate() {
                        if let UserContentPart::Text(text) = part
                            && text.starts_with(UI_CONTEXT_HEADER)
                            && newest_ui_ctx != Some((msg_idx, part_idx))
                        {
                            *text = OMITTED_UI_CONTEXT_PLACEHOLDER.to_string();
                        }
                    }
                }
                ChatMessage::ToolResults { results } => {
                    if keep_tool_ui_tree_idx != Some(msg_idx) {
                        for res in results {
                            if let Value::Object(map) = &mut res.response
                                && map.contains_key("ui_tree")
                            {
                                map.insert(
                                    "ui_tree".to_string(),
                                    Value::String(OMITTED_UI_TREE_PLACEHOLDER.to_string()),
                                );
                            }
                        }
                    }
                }
                ChatMessage::Assistant { .. } => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use bytes::Bytes;
    use llm_client::{AssistantToolCall, ImageAttachment, ToolResultMessage};
    use serde_json::json;

    use super::*;

    fn fake_img(id: u8) -> UserContentPart {
        UserContentPart::Image(ImageAttachment {
            mime_type: "image/jpeg".to_string(),
            data: Bytes::from(vec![id]),
        })
    }

    #[test]
    fn prune_oldest_images_keeps_newest_and_preserves_non_image_turns() {
        let mut history = TrajectoryHistory::new(2);

        history.push(ChatMessage::User {
            parts: vec![UserContentPart::Text("step 0".to_string()), fake_img(0)],
        });
        history.push(ChatMessage::Assistant {
            text: Some("clicking".to_string()),
            tool_calls: vec![AssistantToolCall {
                id: Some("c0".to_string()),
                name: "click".to_string(),
                args: json!({"x": 1}),
                thought_signature: None,
            }],
        });
        history.push(ChatMessage::ToolResults {
            results: vec![ToolResultMessage {
                call_id: Some("c0".to_string()),
                name: "click".to_string(),
                response: json!({"ok": true}),
            }],
        });
        history.push(ChatMessage::User {
            parts: vec![fake_img(1)],
        });
        history.push(ChatMessage::User {
            parts: vec![UserContentPart::Text("step 2".to_string()), fake_img(2)],
        });
        history.push(ChatMessage::User {
            parts: vec![UserContentPart::Text("step 3".to_string()), fake_img(3)],
        });

        assert_eq!(history.image_count(), 2);
        assert_eq!(history.messages().len(), 6);

        // Step 0 lost its image but kept text.
        assert_eq!(
            history.messages()[0],
            ChatMessage::User {
                parts: vec![UserContentPart::Text("step 0".to_string())]
            }
        );
        // Assistant and ToolResults turns untouched.
        assert!(matches!(history.messages()[1], ChatMessage::Assistant { .. }));
        assert!(matches!(
            history.messages()[2],
            ChatMessage::ToolResults { .. }
        ));
        // Image-only user turn got placeholder text.
        assert_eq!(
            history.messages()[3],
            ChatMessage::User {
                parts: vec![UserContentPart::Text(
                    OMITTED_SCREENSHOT_PLACEHOLDER.to_string()
                )]
            }
        );
        // Newest 2 images retained.
        assert_eq!(
            history.messages()[4],
            ChatMessage::User {
                parts: vec![UserContentPart::Text("step 2".to_string()), fake_img(2)]
            }
        );
        assert_eq!(
            history.messages()[5],
            ChatMessage::User {
                parts: vec![UserContentPart::Text("step 3".to_string()), fake_img(3)]
            }
        );
    }

    #[test]
    fn last_user_image_and_replace_last_user_image_work_in_place() {
        let mut history = TrajectoryHistory::new(3);
        assert!(history.last_user_image().is_none());
        assert!(!history.replace_last_user_image(ImageAttachment {
            mime_type: "image/jpeg".to_string(),
            data: Bytes::from(vec![99]),
        }));

        history.push(ChatMessage::User {
            parts: vec![UserContentPart::Text("text only".to_string())],
        });
        assert!(history.last_user_image().is_none());

        history.push(ChatMessage::User {
            parts: vec![fake_img(1), fake_img(2)],
        });
        // Non-image assistant + text-only user turn after the image turn.
        history.push(ChatMessage::Assistant {
            text: Some("ok".to_string()),
            tool_calls: Vec::new(),
        });
        history.push(ChatMessage::User {
            parts: vec![UserContentPart::Text("no image here".to_string())],
        });

        assert_eq!(
            history.last_user_image().map(|img| img.data),
            Some(Bytes::from(vec![2]))
        );

        let replacement = ImageAttachment {
            mime_type: "image/jpeg".to_string(),
            data: Bytes::from(vec![42, 43]),
        };
        assert!(history.replace_last_user_image(replacement.clone()));
        assert_eq!(history.last_user_image(), Some(replacement.clone()));

        // First image in that same message remains unchanged.
        assert_eq!(
            history.messages()[1],
            ChatMessage::User {
                parts: vec![fake_img(1), UserContentPart::Image(replacement)]
            }
        );
    }

    #[test]
    fn zero_max_images_clamps_to_one() {
        let mut history = TrajectoryHistory::new(0);
        history.push(ChatMessage::User {
            parts: vec![fake_img(1)],
        });
        history.push(ChatMessage::User {
            parts: vec![fake_img(2)],
        });
        assert_eq!(history.image_count(), 1);
    }

    #[test]
    fn prune_stale_ui_contexts_keeps_only_newest_user_context() {
        let mut history = TrajectoryHistory::new(4);
        for step in 0..3 {
            history.push(ChatMessage::User {
                parts: vec![
                    UserContentPart::Text(format!("step {step}")),
                    UserContentPart::Text(format!("{UI_CONTEXT_HEADER}snapshot={step}")),
                ],
            });
        }

        assert_eq!(
            history.messages()[0],
            ChatMessage::User {
                parts: vec![
                    UserContentPart::Text("step 0".to_string()),
                    UserContentPart::Text(OMITTED_UI_CONTEXT_PLACEHOLDER.to_string()),
                ]
            }
        );
        assert_eq!(
            history.messages()[1],
            ChatMessage::User {
                parts: vec![
                    UserContentPart::Text("step 1".to_string()),
                    UserContentPart::Text(OMITTED_UI_CONTEXT_PLACEHOLDER.to_string()),
                ]
            }
        );
        assert_eq!(
            history.messages()[2],
            ChatMessage::User {
                parts: vec![
                    UserContentPart::Text("step 2".to_string()),
                    UserContentPart::Text(format!("{UI_CONTEXT_HEADER}snapshot=2")),
                ]
            }
        );
    }

    #[test]
    fn prune_stale_ui_contexts_handles_tool_ui_tree_retention_and_pruning() {
        let mut history = TrajectoryHistory::new(4);
        history.push(ChatMessage::ToolResults {
            results: vec![ToolResultMessage {
                call_id: Some("c0".to_string()),
                name: "device_control".to_string(),
                response: json!({ "ok": true, "ui_tree": { "snapshot_id": 1 } }),
            }],
        });
        // User message WITHOUT UI_CONTEXT_HEADER retains step 0 ui_tree.
        history.push(ChatMessage::User {
            parts: vec![UserContentPart::Text("step 1 no context".to_string())],
        });
        match &history.messages()[0] {
            ChatMessage::ToolResults { results } => {
                assert_eq!(results[0].response["ui_tree"], json!({ "snapshot_id": 1 }));
            }
            _ => panic!("expected tool results"),
        }

        // User message WITH UI_CONTEXT_HEADER prunes step 0 ui_tree.
        history.push(ChatMessage::User {
            parts: vec![
                UserContentPart::Text("step 2 with context".to_string()),
                UserContentPart::Text(format!("{UI_CONTEXT_HEADER}snapshot=2")),
            ],
        });
        match &history.messages()[0] {
            ChatMessage::ToolResults { results } => {
                assert_eq!(
                    results[0].response["ui_tree"],
                    Value::String(OMITTED_UI_TREE_PLACEHOLDER.to_string())
                );
            }
            _ => panic!("expected tool results"),
        }

        // Newer ToolResults with ui_tree is retained even though an older User had UI_CONTEXT_HEADER.
        history.push(ChatMessage::ToolResults {
            results: vec![ToolResultMessage {
                call_id: Some("c1".to_string()),
                name: "device_control".to_string(),
                response: json!({ "ok": true, "ui_tree": { "snapshot_id": 3 } }),
            }],
        });
        match &history.messages()[3] {
            ChatMessage::ToolResults { results } => {
                assert_eq!(results[0].response["ui_tree"], json!({ "snapshot_id": 3 }));
            }
            _ => panic!("expected tool results"),
        }
        // And an even newer ToolResults prunes the previous one.
        history.push(ChatMessage::ToolResults {
            results: vec![ToolResultMessage {
                call_id: Some("c2".to_string()),
                name: "device_control".to_string(),
                response: json!({ "ok": true, "ui_tree": { "snapshot_id": 4 } }),
            }],
        });
        match &history.messages()[3] {
            ChatMessage::ToolResults { results } => {
                assert_eq!(
                    results[0].response["ui_tree"],
                    Value::String(OMITTED_UI_TREE_PLACEHOLDER.to_string())
                );
            }
            _ => panic!("expected tool results"),
        }
        match &history.messages()[4] {
            ChatMessage::ToolResults { results } => {
                assert_eq!(results[0].response["ui_tree"], json!({ "snapshot_id": 4 }));
            }
            _ => panic!("expected tool results"),
        }
    }
}

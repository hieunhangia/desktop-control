use llm_client::{ChatMessage, UserContentPart};

const OMITTED_SCREENSHOT_PLACEHOLDER: &str = "[Earlier screenshot omitted]";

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
    }

    pub fn pop(&mut self) -> Option<ChatMessage> {
        self.messages.pop()
    }

    pub fn messages(&self) -> &[ChatMessage] {
        &self.messages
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
}

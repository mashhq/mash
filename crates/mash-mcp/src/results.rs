//! Present application responses as structured MCP results and text.
use super::{CallToolResult, ContentBlock, Detail, core};

pub(super) fn tool_result(result: Result<core::Response, crate::AppError>) -> CallToolResult {
    tool_result_detailed(result, Detail::Extended)
}

pub(super) fn tool_result_detailed(
    result: Result<core::Response, crate::AppError>,
    detail: Detail,
) -> CallToolResult {
    match result {
        Ok(core::Response::GetAttachment(file)) => attachment_result(file),
        Ok(value) => match core::output::serialize(&value, detail) {
            Ok(json) => match core::output::text::render(&value, detail, &json) {
                Ok(text) => {
                    let mut result = if value.needs_retry() {
                        CallToolResult::structured_error(json)
                    } else {
                        CallToolResult::structured(json)
                    };
                    result.content = vec![ContentBlock::text(text)];
                    result
                }
                Err(_) => CallToolResult::error(vec![ContentBlock::text(
                    "failed to serialize tool response",
                )]),
            },
            Err(_) => CallToolResult::error(vec![ContentBlock::text(
                "failed to serialize tool response",
            )]),
        },
        Err(error) => match (
            serde_json::to_value(&error),
            core::output::text::error(&error),
        ) {
            (Ok(json), Ok(text)) => {
                let mut result = CallToolResult::structured_error(json);
                result.content = vec![ContentBlock::text(text)];
                result
            }
            _ => CallToolResult::error(vec![ContentBlock::text("failed to serialize tool error")]),
        },
    }
}

fn attachment_result(file: crate::attachments::Retrieved) -> CallToolResult {
    let listing = crate::attachments::Listing {
        message_id: file.message_id.clone(),
        attachments: vec![file.attachment.clone()],
    };
    let response = core::Response::ListAttachments(listing);
    let mut result = tool_result(Ok(response));
    if result.is_error == Some(true) {
        return result;
    }
    let uri = format!(
        "mash-attachment://{}/{}",
        file.message_id, file.attachment.id
    );
    let media_type = file.attachment.media_type.clone();
    let block = if matches!(
        media_type.as_str(),
        "image/png" | "image/jpeg" | "image/gif" | "image/webp"
    ) {
        ContentBlock::image(file.data, media_type)
    } else {
        ContentBlock::resource(
            rmcp::model::ResourceContents::blob(file.data, uri).with_mime_type(media_type),
        )
    };
    result.content.push(block);
    result
}

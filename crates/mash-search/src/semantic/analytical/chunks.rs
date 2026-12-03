//! Complete UTF-8 windows with an exact untruncated tokenizer bound.
use crate::AppError;

pub fn chunks<'a>(
    tokenizer: &tokenizers::Tokenizer,
    text: &'a str,
) -> Result<Vec<(&'a str, usize)>, AppError> {
    let mut output = Vec::new();
    let mut start = 0;
    for (count, (offset, _)) in text.char_indices().enumerate() {
        if count > 0 && count % 512 == 0 {
            append(tokenizer, &text[start..offset], &mut output)?;
            start = offset;
        }
    }
    append(tokenizer, &text[start..], &mut output)?;
    Ok(output)
}

fn append<'a>(
    tokenizer: &tokenizers::Tokenizer,
    text: &'a str,
    output: &mut Vec<(&'a str, usize)>,
) -> Result<(), AppError> {
    let count = tokenizer
        .encode(text, false)
        .map_err(|error| AppError::model(format!("embedding tokenization failed: {error}")))?
        .len();
    if count <= 254 {
        output.push((text, count));
        return Ok(());
    }
    let midpoint = text
        .char_indices()
        .nth(text.chars().count() / 2)
        .map(|(offset, _)| offset)
        .filter(|offset| *offset > 0)
        .ok_or_else(|| AppError::model("one character exceeds the embedding token window"))?;
    append(tokenizer, &text[..midpoint], output)?;
    append(tokenizer, &text[midpoint..], output)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn analytical_chunks_preserve_every_unicode_byte() {
        let model = tokenizers::models::wordlevel::WordLevel::builder()
            .vocab([("[UNK]".to_owned(), 0)].into_iter().collect())
            .unk_token("[UNK]".into())
            .build()
            .unwrap();
        let mut tokenizer = tokenizers::Tokenizer::new(model);
        tokenizer.with_pre_tokenizer(Some(tokenizers::pre_tokenizers::whitespace::Whitespace {}));
        let text = format!("{}{}", "你好 abc 🦀 ".repeat(400), ". ".repeat(600));
        let chunks = chunks(&tokenizer, &text).unwrap();
        assert!(chunks.len() > 1);
        assert!(chunks.iter().all(|(_, tokens)| *tokens <= 254));
        assert_eq!(
            chunks.iter().map(|(text, _)| *text).collect::<String>(),
            text
        );
    }
}

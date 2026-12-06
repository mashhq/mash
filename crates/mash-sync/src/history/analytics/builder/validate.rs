use super::{Arithmetic, Grain, Request, filters, measures};
use crate::AppError;

pub(super) fn request(request: &Request) -> Result<Grain, AppError> {
    if request.version != 1 {
        return Err(AppError::usage(
            "unsupported builder version; supported version is 1",
        ));
    }
    let encoded = serde_json::to_vec(request)
        .map_err(|error| AppError::usage(format!("invalid builder request: {error}")))?;
    if encoded.len() > 65_536
        || request.measures.len() + request.aggregates.len() > 32
        || request.group_by.len() > 16
        || request.select.len() > 64
        || request.order_by.len() > 32
        || request.calculations.len() > 16
    {
        return Err(AppError::usage(
            "builder supports 64 KiB requests, 32 aggregates, 16 dimensions, 64 selected columns, 32 sort keys and 16 calculations",
        ));
    }
    if let Some(limit) = request.limit
        && !(1..=100_000).contains(&limit)
    {
        return Err(AppError::usage(
            "builder limit must be between 1 and 100000",
        ));
    }
    if let Some(evidence) = &request.evidence
        && !(1..=1000).contains(&evidence.limit)
    {
        return Err(AppError::usage(
            "evidence limit must be between 1 and 1000 conversations",
        ));
    }
    let mut grain = request.grain;
    for measure in &request.measures {
        let definition = measures::definition(&measure.name)?;
        if grain.is_some_and(|grain| grain != definition.grain) {
            return Err(AppError::usage(format!(
                "measure {} has {:?} grain and cannot share this result with {grain:?}; request separate results",
                measure.name, definition.grain
            )));
        }
        grain = Some(definition.grain);
    }
    let grain =
        grain.ok_or_else(|| AppError::usage("choose a named measure or declare the row grain"))?;
    if request.measures.is_empty() && request.aggregates.is_empty() && request.select.is_empty() {
        return Err(AppError::usage(
            "choose a measure, aggregate or explicit row selection",
        ));
    }
    if request.session.is_some() && grain != Grain::Sessions {
        return Err(AppError::usage("session settings require sessions grain"));
    }
    if let Some(session) = &request.session
        && (!session.idle_minutes.is_finite()
            || session.idle_minutes <= 0.0
            || !(session.idle_minutes * 60.0).is_finite())
    {
        return Err(AppError::usage(
            "session idle_minutes must be finite and positive",
        ));
    }
    let mut remaining = 128;
    for filter in request
        .filter
        .iter()
        .chain(request.having.iter())
        .chain(
            request
                .measures
                .iter()
                .filter_map(|measure| measure.filter.as_ref()),
        )
        .chain(
            request
                .aggregates
                .iter()
                .filter_map(|aggregate| aggregate.filter.as_ref()),
        )
    {
        filters::validate(filter, 0, &mut remaining)?;
    }
    let mut remaining = 128;
    for calculation in &request.calculations {
        arithmetic(&calculation.expression, 0, &mut remaining)?;
    }
    Ok(grain)
}

pub(super) fn alias(alias: &str) -> Result<(), AppError> {
    if alias.is_empty()
        || alias.len() > 63
        || alias.starts_with("mash_")
        || !alias.bytes().enumerate().all(|(index, byte)| {
            byte.is_ascii_lowercase() || byte == b'_' || (index > 0 && byte.is_ascii_digit())
        })
    {
        return Err(AppError::usage(
            "output aliases require 1–63 lowercase ASCII letters, digits or underscores and cannot start with a digit or mash_",
        ));
    }
    Ok(())
}

fn arithmetic(
    expression: &Arithmetic,
    depth: usize,
    remaining: &mut usize,
) -> Result<(), AppError> {
    if depth > 8 || *remaining == 0 {
        return Err(AppError::usage(
            "arithmetic exceeds depth 8 or 128 expressions",
        ));
    }
    *remaining -= 1;
    match expression {
        Arithmetic::Add { left, right }
        | Arithmetic::Subtract { left, right }
        | Arithmetic::Multiply { left, right }
        | Arithmetic::Divide { left, right } => {
            arithmetic(left, depth + 1, remaining)?;
            arithmetic(right, depth + 1, remaining)?;
        }
        _ => {}
    }
    Ok(())
}

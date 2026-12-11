//! Restores PII-redacted sentinels in sync and streaming execution responses.

use super::*;

pub(super) fn collect_response_headers(headers: &http::HeaderMap) -> BTreeMap<String, String> {
    let connection_declared = aether_common::http::connection_declared_header_names(
        headers
            .get_all(http::header::CONNECTION)
            .iter()
            .filter_map(|value| value.to_str().ok()),
    );
    headers
        .iter()
        .filter_map(|(name, value)| {
            let normalized = name.as_str().to_ascii_lowercase();
            if crate::headers::should_skip_response_header(&normalized)
                || connection_declared.contains(&normalized)
            {
                return None;
            }
            value
                .to_str()
                .ok()
                .map(|value| (normalized, value.to_string()))
        })
        .collect()
}

pub(super) fn replace_response_headers(
    headers: &mut http::HeaderMap,
    values: &BTreeMap<String, String>,
) -> Result<(), GatewayError> {
    headers.clear();
    for (name, value) in values {
        headers.insert(
            HeaderName::from_bytes(name.as_bytes())
                .map_err(|err| GatewayError::Internal(err.to_string()))?,
            HeaderValue::from_str(value).map_err(|err| GatewayError::Internal(err.to_string()))?,
        );
    }
    Ok(())
}

pub(super) fn take_redaction_session_for_response(
    headers: &http::HeaderMap,
    redaction_slot: &crate::privacy::RedactionSessionSlot,
) -> Option<crate::privacy::RedactionSession> {
    let candidate_id = headers
        .get(CONTROL_CANDIDATE_ID_HEADER)
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .filter(|value| !value.is_empty());
    redaction_slot.take_for_candidate(candidate_id)
}

pub(super) async fn restore_redacted_sync_execution_response(
    response: Response<Body>,
    redaction_slot: &crate::privacy::RedactionSessionSlot,
) -> Result<Response<Body>, GatewayError> {
    let (mut parts, body) = response.into_parts();
    let Some(session) = take_redaction_session_for_response(&parts.headers, redaction_slot) else {
        return Ok(Response::from_parts(parts, body));
    };
    let mut headers = collect_response_headers(&parts.headers);
    let response_body_limit = crate::headers::max_redacted_sync_response_body_bytes();
    let body_bytes = to_bytes(
        body,
        usize::try_from(response_body_limit).unwrap_or(usize::MAX),
    )
    .await
    .map_err(|err| {
        GatewayError::Internal(format!(
            "failed to buffer redacted sync response within {response_body_limit} bytes: {err}"
        ))
    })?;
    let restored =
        crate::privacy::restore_sync_response_body(&mut headers, body_bytes.as_ref(), &session)?;
    replace_response_headers(&mut parts.headers, &headers)?;
    Ok(Response::from_parts(parts, Body::from(restored.body)))
}

pub(super) fn restore_redacted_stream_execution_response(
    response: Response<Body>,
    redaction_slot: &crate::privacy::RedactionSessionSlot,
) -> Result<Response<Body>, GatewayError> {
    let (mut parts, body) = response.into_parts();
    let Some(session) = take_redaction_session_for_response(&parts.headers, redaction_slot) else {
        return Ok(Response::from_parts(parts, body));
    };
    let headers = collect_response_headers(&parts.headers);
    let _ = crate::privacy::StreamingResponseRestorer::new(&headers, &session)?;
    replace_response_headers(&mut parts.headers, &headers)?;
    parts.headers.remove(http::header::CONTENT_LENGTH);
    let stream_headers = headers;
    let stream = async_stream::stream! {
        let mut restorer = match crate::privacy::StreamingResponseRestorer::new(&stream_headers, &session) {
            Ok(restorer) => restorer,
            Err(err) => {
                yield Err(std::io::Error::other(format!("{err:?}")));
                return;
            }
        };
        let mut body_stream = body.into_data_stream();
        while let Some(chunk) = body_stream.next().await {
            match chunk {
                Ok(chunk) => match restorer.push_chunk(chunk.as_ref()) {
                    Ok(restored) if restored.is_empty() => {}
                    Ok(restored) => yield Ok(Bytes::from(restored)),
                    Err(err) => {
                        yield Err(std::io::Error::other(format!("{err:?}")));
                        return;
                    }
                },
                Err(err) => {
                    yield Err(std::io::Error::other(err.to_string()));
                    return;
                }
            }
        }
        match restorer.finish() {
            Ok(restored) if restored.is_empty() => {}
            Ok(restored) => yield Ok(Bytes::from(restored)),
            Err(err) => yield Err(std::io::Error::other(format!("{err:?}"))),
        }
    };
    Ok(Response::from_parts(parts, Body::from_stream(stream)))
}

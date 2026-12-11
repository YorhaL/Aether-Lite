use aether_db::DataLayerError;

use super::state::GatewayDataState;

pub(crate) use aether_db::repository::candidates::{
    RequestCandidateFinalStatus, RequestCandidateTrace,
};

pub(crate) async fn read_request_candidate_trace(
    state: &GatewayDataState,
    request_id: &str,
    attempted_only: bool,
) -> Result<Option<RequestCandidateTrace>, DataLayerError> {
    let all_candidates = if attempted_only {
        state
            .list_attempted_request_candidates_by_request_id(request_id)
            .await?
    } else {
        state
            .list_request_candidates_by_request_id(request_id)
            .await?
    };
    Ok(RequestCandidateTrace::from_candidates(
        request_id,
        all_candidates,
        attempted_only,
    ))
}

#[cfg(test)]
mod tests {
    use super::super::GatewayDataState;
    use super::{read_request_candidate_trace, RequestCandidateFinalStatus};
    use aether_db::repository::candidates::{
        derive_request_candidate_final_status, RequestCandidateStatus, StoredRequestCandidate,
    };
    use std::sync::Arc;

    fn sample_candidate(
        id: &str,
        request_id: &str,
        candidate_index: i32,
        status: RequestCandidateStatus,
        started_at_unix_ms: Option<i64>,
        latency_ms: Option<i32>,
        status_code: Option<i32>,
    ) -> StoredRequestCandidate {
        StoredRequestCandidate::new(
            id.to_string(),
            request_id.to_string(),
            Some("user-1".to_string()),
            Some("api-key-1".to_string()),
            Some("alice".to_string()),
            Some("default".to_string()),
            candidate_index,
            0,
            Some("provider-1".to_string()),
            Some("endpoint-1".to_string()),
            Some("provider-key-1".to_string()),
            status,
            None,
            false,
            status_code,
            None,
            None,
            latency_ms,
            Some(1),
            None,
            None,
            (100 + i64::from(candidate_index)) * 1_000,
            started_at_unix_ms.map(|v| v * 1_000),
            started_at_unix_ms.map(|value| (value + 1) * 1_000),
        )
        .expect("candidate should build")
    }

    #[test]
    fn derive_final_status_prefers_success() {
        let candidates = vec![sample_candidate(
            "cand-1",
            "req-1",
            0,
            RequestCandidateStatus::Success,
            Some(100),
            Some(25),
            Some(200),
        )];

        assert_eq!(
            derive_request_candidate_final_status(&candidates),
            RequestCandidateFinalStatus::Success
        );
    }
}

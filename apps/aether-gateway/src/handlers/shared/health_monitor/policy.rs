use serde::Serialize;

pub(super) const POLICY_VERSION: &str = "service-health-v2";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum HealthStatus {
    Healthy,
    Degraded,
    Unavailable,
    Unknown,
}

#[derive(Clone, Debug, Serialize)]
pub(super) struct HealthPolicy {
    pub version: &'static str,
    pub minimum_samples: u64,
    pub healthy_threshold: f64,
    pub degraded_threshold: f64,
}

impl Default for HealthPolicy {
    fn default() -> Self {
        Self {
            version: POLICY_VERSION,
            minimum_samples: 5,
            healthy_threshold: 0.99,
            degraded_threshold: 0.95,
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub(super) struct HealthRatio {
    pub numerator: u64,
    pub denominator: u64,
    pub value: Option<f64>,
}

impl HealthRatio {
    pub fn new(numerator: u64, denominator: u64) -> Self {
        Self {
            numerator,
            denominator,
            value: (denominator > 0).then(|| numerator as f64 / denominator as f64),
        }
    }
}

impl HealthPolicy {
    fn evaluate_ratio(&self, successes: u64, failures: u64, unknown: u64) -> HealthStatus {
        let samples = successes.saturating_add(failures);
        if unknown > 0 {
            let total = samples.saturating_add(unknown);
            let worst_possible_rate = successes as f64 / total as f64;
            if worst_possible_rate >= self.healthy_threshold {
                return HealthStatus::Healthy;
            }
            let best_possible_rate = successes.saturating_add(unknown) as f64 / total as f64;
            if best_possible_rate < self.degraded_threshold {
                return HealthStatus::Unavailable;
            }
            if worst_possible_rate >= self.degraded_threshold
                && best_possible_rate < self.healthy_threshold
            {
                return HealthStatus::Degraded;
            }
            return HealthStatus::Unknown;
        }
        let ratio = successes as f64 / samples as f64;
        if ratio >= self.healthy_threshold {
            HealthStatus::Healthy
        } else if ratio >= self.degraded_threshold {
            HealthStatus::Degraded
        } else {
            HealthStatus::Unavailable
        }
    }

    /// Evaluates window-level or recent-window service health status.
    ///
    /// - 3+ pure service failures with zero successes immediately report `Unavailable`, even below
    ///   `minimum_samples`.
    /// - Below `minimum_samples` (default 5), status stays `Unknown` to avoid classifying tiny
    ///   healthy samples.
    /// - Between `minimum_samples` and 19 classified samples, 1-2 isolated failures soften
    ///   `Unavailable` to `Degraded` so a single transient error does not trigger a full outage.
    pub fn status(&self, successes: u64, failures: u64, unknown: u64) -> HealthStatus {
        let samples = successes.saturating_add(failures);
        if failures >= 3 && successes == 0 {
            if unknown == 0 {
                return HealthStatus::Unavailable;
            }
            let total = samples.saturating_add(unknown);
            let best_possible_rate = unknown as f64 / total as f64;
            if best_possible_rate < self.degraded_threshold {
                return HealthStatus::Unavailable;
            }
        }
        if samples < self.minimum_samples {
            return HealthStatus::Unknown;
        }
        let raw = self.evaluate_ratio(successes, failures, unknown);
        if raw == HealthStatus::Unavailable && samples < 20 && failures < 3 {
            return HealthStatus::Degraded;
        }
        raw
    }

    /// Evaluates a single timeline segment without requiring the full-window minimum sample count.
    pub fn bucket_status(&self, successes: u64, failures: u64, unknown: u64) -> HealthStatus {
        let samples = successes.saturating_add(failures);
        if samples == 0 {
            return HealthStatus::Unknown;
        }
        if failures == 0 && unknown == 0 {
            return HealthStatus::Healthy;
        }
        if samples < self.minimum_samples {
            if unknown > 0 {
                let total = samples.saturating_add(unknown);
                let best_possible_rate = successes.saturating_add(unknown) as f64 / total as f64;
                if successes == 0 && failures >= 2 && best_possible_rate < self.degraded_threshold {
                    return HealthStatus::Unavailable;
                }
                if failures > 0 {
                    return HealthStatus::Degraded;
                }
                return HealthStatus::Unknown;
            }
            if successes == 0 && failures >= 2 {
                return HealthStatus::Unavailable;
            }
            return HealthStatus::Degraded;
        }
        let raw = self.evaluate_ratio(successes, failures, unknown);
        if raw == HealthStatus::Unavailable && samples < 20 && failures < 2 {
            return HealthStatus::Degraded;
        }
        raw
    }
}

/// Strict worst-case status across active (non-unknown) targets, used by alert probes.
/// Idle / unknown targets never downgrade an otherwise healthy system; returns `Unknown` only
/// when no target has a determined status.
pub(super) fn overall_status(statuses: impl Iterator<Item = HealthStatus>) -> HealthStatus {
    let mut has_determined = false;
    let mut result = HealthStatus::Healthy;
    for status in statuses {
        match status {
            HealthStatus::Unavailable => return HealthStatus::Unavailable,
            HealthStatus::Degraded => {
                has_determined = true;
                result = HealthStatus::Degraded;
            }
            HealthStatus::Healthy => {
                has_determined = true;
            }
            HealthStatus::Unknown => {}
        }
    }
    if has_determined {
        result
    } else {
        HealthStatus::Unknown
    }
}

/// Summary status for status pages and dashboards: ignores idle (`Unknown`) catalog objects and
/// distinguishes partial outages (`Degraded`) from major outages (`Unavailable`).
pub(super) fn summary_overall_status(
    statuses: impl Iterator<Item = HealthStatus>,
    overall_traffic_status: HealthStatus,
) -> HealthStatus {
    let mut healthy = 0usize;
    let mut degraded = 0usize;
    let mut unavailable = 0usize;
    for status in statuses {
        match status {
            HealthStatus::Healthy => healthy += 1,
            HealthStatus::Degraded => degraded += 1,
            HealthStatus::Unavailable => unavailable += 1,
            HealthStatus::Unknown => {}
        }
    }
    let determined = healthy + degraded + unavailable;
    if determined == 0 {
        return HealthStatus::Unknown;
    }
    if unavailable == 0 && degraded == 0 {
        return HealthStatus::Healthy;
    }
    if unavailable == determined
        || (unavailable > 0 && overall_traffic_status == HealthStatus::Unavailable)
    {
        return HealthStatus::Unavailable;
    }
    HealthStatus::Degraded
}

//! Candidate detection: regex rules, validators (Luhn, resident ID, entropy) and overlap selection.

use super::*;

pub(super) static EMAIL_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)[A-Z0-9._%+-]{1,64}@[A-Z0-9.-]{1,253}\.[A-Z]{2,63}")
        .expect("email regex should compile")
});
pub(super) static CN_MOBILE_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?:\+?86[- ]?)?1[3-9]\d[- ]?\d{4}[- ]?\d{4}")
        .expect("cn mobile regex should compile")
});
pub(super) static CN_LANDLINE_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?:\+?86[- ]?)?0\d{2,3}[- ]\d{7,8}(?:-\d{1,6})?")
        .expect("cn landline regex should compile")
});
pub(super) static E164_PHONE_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\+[1-9]\d(?:[ -]?\d){6,13}\d").expect("e164 phone regex should compile")
});
pub(super) static CN_ID_REGEX: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\b\d{17}[\dX]\b").expect("cn id regex should compile"));
pub(super) static PAYMENT_CARD_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\b(?:\d[ -]?){12,18}\d\b").expect("payment card regex should compile")
});
pub(super) static IPV4_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\b(?:\d{1,3}\.){3}\d{1,3}\b").expect("ipv4 regex should compile")
});
pub(super) static OPENAI_KEY_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\bsk-(?:proj-)?[A-Za-z0-9_-]{20,}\b").expect("openai key regex should compile")
});
pub(super) static ANTHROPIC_KEY_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\bsk-ant-[A-Za-z0-9_-]{20,}\b").expect("anthropic key regex should compile")
});
pub(super) static GITHUB_TOKEN_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\b(?:gh[pousr]_[A-Za-z0-9_]{30,}|github_pat_[A-Za-z0-9_]{30,})\b")
        .expect("github token regex should compile")
});
pub(super) static SLACK_TOKEN_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\bxox[baprs]-[A-Za-z0-9-]{20,}\b").expect("slack token regex should compile")
});
pub(super) static AWS_KEY_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\b(?:AKIA|ASIA)[0-9A-Z]{16}\b").expect("aws key regex should compile")
});
pub(super) static BEARER_TOKEN_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\bBearer\s+[A-Za-z0-9._~+/=-]{20,}")
        .expect("bearer token regex should compile")
});
pub(super) static JWT_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\b[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,}\b")
        .expect("jwt regex should compile")
});
pub(super) static ACCESS_TOKEN_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)\baccess[_-]?token\s*[:=]\s*["']?[A-Za-z0-9._~+/=-]{20,}"#)
        .expect("access token regex should compile")
});
pub(super) static SECRET_KEY_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?i)\b(?:secret|agent[_-]?private)[_-]?key\s*[:=]\s*["']?[A-Za-z0-9._~+/=-]{20,}"#,
    )
    .expect("secret key regex should compile")
});
pub(super) static HIGH_ENTROPY_TOKEN_REGEX: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\b[A-Za-z0-9_-]{32,}\b").expect("api key regex should compile"));
pub(super) static SENTINEL_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"<[A-Z0-9_]+:[A-Z0-9_]+:[A-Z2-7]{20}>").expect("sentinel regex should compile")
});

#[derive(Clone)]
pub(super) struct Candidate {
    pub(super) rule_label: String,
    pub(super) kind: Option<RedactionKind>,
    pub(super) start: usize,
    pub(super) end: usize,
    pub(super) value: String,
    pub(super) priority: u16,
}

impl Candidate {
    pub(super) fn new(
        rule_label: impl Into<String>,
        kind: Option<RedactionKind>,
        start: usize,
        end: usize,
        value: &str,
        priority: u16,
    ) -> Self {
        Self {
            rule_label: rule_label.into(),
            kind,
            start,
            end,
            value: value.to_string(),
            priority,
        }
    }

    pub(super) fn len(&self) -> usize {
        self.end.saturating_sub(self.start)
    }
}

pub(super) fn detect_candidates(input: &str) -> Vec<Candidate> {
    detect_candidates_with_probe(input, None)
}

pub(super) fn detect_candidates_with_probe(
    input: &str,
    mut probe: Option<&mut DetectorProbe>,
) -> Vec<Candidate> {
    // Segment-level scan-bypass cache is intentionally deferred until profiling shows regex scanning is the bottleneck.
    let mut candidates = Vec::new();

    if input.contains('@') {
        push_regex_candidates(
            input,
            &EMAIL_REGEX,
            RedactionKind::Email,
            10,
            &mut candidates,
            probe.as_deref_mut(),
            |value| value.contains('@'),
        );
    }

    let digit_count = input.chars().filter(|ch| ch.is_ascii_digit()).count();
    if digit_count >= 8 {
        push_regex_candidates(
            input,
            &CN_MOBILE_REGEX,
            RedactionKind::ChinaMobile,
            20,
            &mut candidates,
            probe.as_deref_mut(),
            is_valid_cn_mobile,
        );
        push_regex_candidates(
            input,
            &CN_LANDLINE_REGEX,
            RedactionKind::ChinaLandline,
            21,
            &mut candidates,
            probe.as_deref_mut(),
            is_valid_cn_landline,
        );
        push_regex_candidates(
            input,
            &E164_PHONE_REGEX,
            RedactionKind::Phone,
            30,
            &mut candidates,
            probe.as_deref_mut(),
            is_valid_e164_phone,
        );
        push_regex_candidates(
            input,
            &CN_ID_REGEX,
            RedactionKind::ChinaResidentId,
            40,
            &mut candidates,
            probe.as_deref_mut(),
            is_valid_cn_resident_id,
        );
        push_regex_candidates(
            input,
            &PAYMENT_CARD_REGEX,
            RedactionKind::PaymentCard,
            50,
            &mut candidates,
            probe.as_deref_mut(),
            is_valid_payment_card,
        );
    }

    if input.contains('.') {
        push_regex_candidates(
            input,
            &IPV4_REGEX,
            RedactionKind::Ipv4,
            60,
            &mut candidates,
            probe.as_deref_mut(),
            |value| value.parse::<Ipv4Addr>().is_ok(),
        );
        push_regex_candidates(
            input,
            &JWT_REGEX,
            RedactionKind::Jwt,
            120,
            &mut candidates,
            probe.as_deref_mut(),
            is_valid_jwt_like,
        );
    }

    if input.contains(':') {
        candidates.extend(detect_ipv6_candidates(input));
    }

    if input.contains("sk-") {
        push_regex_candidates(
            input,
            &OPENAI_KEY_REGEX,
            RedactionKind::OpenAiKey,
            80,
            &mut candidates,
            probe.as_deref_mut(),
            |_| true,
        );
    }
    if input.contains("sk-ant-") {
        push_regex_candidates(
            input,
            &ANTHROPIC_KEY_REGEX,
            RedactionKind::AnthropicKey,
            70,
            &mut candidates,
            probe.as_deref_mut(),
            |_| true,
        );
    }
    if input.contains("ghp_")
        || input.contains("gho_")
        || input.contains("ghu_")
        || input.contains("ghs_")
        || input.contains("ghr_")
        || input.contains("github_pat_")
    {
        push_regex_candidates(
            input,
            &GITHUB_TOKEN_REGEX,
            RedactionKind::GitHubToken,
            90,
            &mut candidates,
            probe.as_deref_mut(),
            |_| true,
        );
    }
    if input.contains("xox") {
        push_regex_candidates(
            input,
            &SLACK_TOKEN_REGEX,
            RedactionKind::SlackToken,
            100,
            &mut candidates,
            probe.as_deref_mut(),
            |_| true,
        );
    }
    if input.contains("AKIA") || input.contains("ASIA") {
        push_regex_candidates(
            input,
            &AWS_KEY_REGEX,
            RedactionKind::AwsKey,
            110,
            &mut candidates,
            probe.as_deref_mut(),
            |_| true,
        );
    }
    if input.contains("Bearer ") || input.contains("bearer ") {
        push_regex_candidates(
            input,
            &BEARER_TOKEN_REGEX,
            RedactionKind::BearerToken,
            115,
            &mut candidates,
            probe.as_deref_mut(),
            is_valid_bearer_token,
        );
    }
    if input.contains("access_token")
        || input.contains("access-token")
        || input.contains("AccessToken")
    {
        push_regex_candidates(
            input,
            &ACCESS_TOKEN_REGEX,
            RedactionKind::AccessToken,
            116,
            &mut candidates,
            probe.as_deref_mut(),
            is_valid_named_token,
        );
    }
    if input.contains("secret_key")
        || input.contains("secret-key")
        || input.contains("SecretKey")
        || input.contains("agent_private_key")
        || input.contains("agent-private-key")
        || input.contains("agentPrivateKey")
    {
        push_regex_candidates(
            input,
            &SECRET_KEY_REGEX,
            RedactionKind::SecretKey,
            117,
            &mut candidates,
            probe.as_deref_mut(),
            is_valid_named_token,
        );
    }

    if input_may_contain_high_entropy_token(input) {
        push_regex_candidates(
            input,
            &HIGH_ENTROPY_TOKEN_REGEX,
            RedactionKind::ApiKey,
            200,
            &mut candidates,
            probe,
            is_strict_high_entropy_token,
        );
    }

    candidates.retain(|candidate| !looks_like_existing_sentinel(&candidate.value));
    candidates
}

pub(super) fn detect_candidates_for_session_config(
    input: &str,
    config: &RedactionSessionConfig,
    probe: Option<&mut DetectorProbe>,
) -> Vec<Candidate> {
    if let Some(rules) = config.rules.as_ref() {
        return detect_candidates_from_compiled_rules(input, rules, probe);
    }
    detect_candidates(input)
        .into_iter()
        .filter(|candidate| candidate.kind.is_some_and(|kind| config.kind_enabled(kind)))
        .collect()
}

pub(super) fn detect_candidates_from_compiled_rules(
    input: &str,
    rules: &[CompiledRedactionRule],
    mut probe: Option<&mut DetectorProbe>,
) -> Vec<Candidate> {
    let mut candidates = Vec::new();
    for rule in rules {
        if rule.kinds.is_empty() {
            push_compiled_rule_candidates(input, rule, &mut candidates, probe.as_deref_mut());
            continue;
        }
        for kind in &rule.kinds {
            push_compiled_rule_candidate(input, rule, *kind, &mut candidates, probe.as_deref_mut());
        }
    }
    candidates.retain(|candidate| !looks_like_existing_sentinel(&candidate.value));
    candidates
}

pub(super) fn push_compiled_rule_candidates(
    input: &str,
    rule: &CompiledRedactionRule,
    candidates: &mut Vec<Candidate>,
    mut probe: Option<&mut DetectorProbe>,
) {
    for matched in rule.regex.find_iter(input) {
        let value = matched.as_str();
        if !has_token_boundary(input, matched.start(), matched.end()) {
            continue;
        }
        if probe.is_some() {
            // Custom rules have no validator call accounting.
            candidates.push(Candidate::new(
                rule.rule_label.clone(),
                None,
                matched.start(),
                matched.end(),
                value,
                rule.custom_priority,
            ));
            continue;
        }
        candidates.push(Candidate::new(
            rule.rule_label.clone(),
            None,
            matched.start(),
            matched.end(),
            value,
            rule.custom_priority,
        ));
    }
}

pub(super) fn push_compiled_rule_candidate(
    input: &str,
    rule: &CompiledRedactionRule,
    kind: RedactionKind,
    candidates: &mut Vec<Candidate>,
    mut probe: Option<&mut DetectorProbe>,
) {
    for matched in rule.regex.find_iter(input) {
        let value = matched.as_str();
        if !has_token_boundary(input, matched.start(), matched.end()) {
            continue;
        }
        if let Some(probe) = probe.as_deref_mut() {
            probe.record_validator_call(kind);
        }
        if redaction_candidate_is_valid(kind, value) {
            candidates.push(Candidate::new(
                rule.rule_label.clone(),
                Some(kind),
                matched.start(),
                matched.end(),
                value,
                candidate_priority(Some(kind), rule.custom_priority),
            ));
        }
    }
}

pub(super) fn push_regex_candidates(
    input: &str,
    regex: &Regex,
    kind: RedactionKind,
    priority: u16,
    candidates: &mut Vec<Candidate>,
    mut probe: Option<&mut DetectorProbe>,
    validator: impl Fn(&str) -> bool,
) {
    for matched in regex.find_iter(input) {
        let value = matched.as_str();
        if !has_token_boundary(input, matched.start(), matched.end()) {
            continue;
        }
        if let Some(probe) = probe.as_deref_mut() {
            probe.record_validator_call(kind);
        }
        if validator(value) {
            candidates.push(Candidate::new(
                kind.label(),
                Some(kind),
                matched.start(),
                matched.end(),
                value,
                priority,
            ));
        }
    }
}

pub(super) fn detect_ipv6_candidates(input: &str) -> Vec<Candidate> {
    let mut candidates = Vec::new();
    let mut start = None;
    for (index, ch) in input.char_indices() {
        if ch.is_ascii_hexdigit() || ch == ':' || ch == '.' {
            start.get_or_insert(index);
            continue;
        }
        if let Some(token_start) = start.take() {
            push_ipv6_candidate(input, token_start, index, &mut candidates);
        }
    }
    if let Some(token_start) = start {
        push_ipv6_candidate(input, token_start, input.len(), &mut candidates);
    }
    candidates
}

pub(super) fn push_ipv6_candidate(
    input: &str,
    start: usize,
    end: usize,
    candidates: &mut Vec<Candidate>,
) {
    let value = &input[start..end];
    if value.contains(':') && value.parse::<Ipv6Addr>().is_ok() {
        candidates.push(Candidate::new(
            RedactionKind::Ipv6.label(),
            Some(RedactionKind::Ipv6),
            start,
            end,
            value,
            65,
        ));
    }
}

pub(super) fn select_non_overlapping(mut candidates: Vec<Candidate>) -> Vec<Candidate> {
    candidates.sort_by(|left, right| {
        right
            .len()
            .cmp(&left.len())
            .then_with(|| left.priority.cmp(&right.priority))
            .then_with(|| left.start.cmp(&right.start))
    });
    let mut occupied = HashSet::new();
    let mut selected = Vec::new();
    for candidate in candidates {
        if (candidate.start..candidate.end).any(|index| occupied.contains(&index)) {
            continue;
        }
        occupied.extend(candidate.start..candidate.end);
        selected.push(candidate);
    }
    selected.sort_by_key(|candidate| candidate.start);
    selected
}

pub(super) fn has_token_boundary(input: &str, start: usize, end: usize) -> bool {
    !has_sensitive_token_before(input, start) && !has_sensitive_token_after(input, end)
}

pub(super) fn is_sensitive_token_char(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-' | '.' | '@')
}

pub(super) fn has_sensitive_token_before(input: &str, start: usize) -> bool {
    let Some(before) = input[..start].chars().next_back() else {
        return false;
    };
    if before != '.' {
        return is_sensitive_token_char(before);
    }
    input[..start - before.len_utf8()]
        .chars()
        .next_back()
        .is_some_and(is_sensitive_token_char)
}

pub(super) fn has_sensitive_token_after(input: &str, end: usize) -> bool {
    let Some(after) = input[end..].chars().next() else {
        return false;
    };
    if after != '.' {
        return is_sensitive_token_char(after);
    }
    input[end + after.len_utf8()..]
        .chars()
        .next()
        .is_some_and(is_sensitive_token_char)
}

pub(super) fn input_may_contain_high_entropy_token(input: &str) -> bool {
    let mut token_len = 0usize;
    let mut class_mask = 0u8;
    for ch in input.chars() {
        let class = high_entropy_token_char_class(ch);
        if class == 0 {
            if token_len >= 32 && class_mask.count_ones() >= 3 {
                return true;
            }
            token_len = 0;
            class_mask = 0;
            continue;
        }
        token_len += 1;
        class_mask |= class;
    }
    token_len >= 32 && class_mask.count_ones() >= 3
}

pub(super) fn high_entropy_token_char_class(ch: char) -> u8 {
    match ch {
        'a'..='z' => 0b0001,
        'A'..='Z' => 0b0010,
        '0'..='9' => 0b0100,
        '_' | '-' => 0b1000,
        _ => 0,
    }
}

pub(super) fn digits_only(value: &str) -> String {
    value.chars().filter(|ch| ch.is_ascii_digit()).collect()
}

pub(super) fn is_valid_cn_mobile(value: &str) -> bool {
    let mut digits = digits_only(value);
    if digits.len() == 13 && digits.starts_with("86") {
        digits = digits[2..].to_string();
    }
    digits.len() == 11
        && digits.starts_with('1')
        && digits
            .as_bytes()
            .get(1)
            .is_some_and(|digit| matches!(digit, b'3'..=b'9'))
}

pub(super) fn is_valid_cn_landline(value: &str) -> bool {
    if !value.contains('-') {
        return false;
    }
    let mut digits = digits_only(value);
    if digits.len() >= 12 && digits.starts_with("86") {
        digits = digits[2..].to_string();
    }
    digits.starts_with('0') && (10..=17).contains(&digits.len())
}

pub(super) fn is_valid_e164_phone(value: &str) -> bool {
    if !value.starts_with('+') {
        return false;
    }
    let digits = digits_only(value);
    (8..=15).contains(&digits.len()) && !digits.starts_with('0')
}

pub(super) fn is_valid_cn_resident_id(value: &str) -> bool {
    if value.len() != 18 || !value[..17].chars().all(|ch| ch.is_ascii_digit()) {
        return false;
    }
    let birth = &value[6..14];
    let year = birth[0..4].parse::<i32>().ok();
    let month = birth[4..6].parse::<u32>().ok();
    let day = birth[6..8].parse::<u32>().ok();
    if year
        .zip(month)
        .zip(day)
        .and_then(|((year, month), day)| NaiveDate::from_ymd_opt(year, month, day))
        .is_none()
    {
        return false;
    }

    const WEIGHTS: [u32; 17] = [7, 9, 10, 5, 8, 4, 2, 1, 6, 3, 7, 9, 10, 5, 8, 4, 2];
    const CHECK_CODES: [char; 11] = ['1', '0', 'X', '9', '8', '7', '6', '5', '4', '3', '2'];
    let checksum = value[..17]
        .chars()
        .zip(WEIGHTS)
        .map(|(digit, weight)| digit.to_digit(10).unwrap_or_default() * weight)
        .sum::<u32>();
    let expected = CHECK_CODES[(checksum % 11) as usize];
    value
        .chars()
        .nth(17)
        .is_some_and(|actual| actual.to_ascii_uppercase() == expected)
}

pub(super) fn is_valid_payment_card(value: &str) -> bool {
    let digits = digits_only(value);
    if !(13..=19).contains(&digits.len())
        || digits
            .chars()
            .all(|ch| ch == digits.chars().next().unwrap_or_default())
    {
        return false;
    }
    if !matches!(digits.as_bytes().first(), Some(b'3' | b'4' | b'5' | b'6')) {
        return false;
    }
    luhn_valid(&digits)
}

pub(super) fn luhn_valid(digits: &str) -> bool {
    let mut sum = 0u32;
    let mut double = false;
    for digit in digits.chars().rev().filter_map(|ch| ch.to_digit(10)) {
        let mut value = digit;
        if double {
            value *= 2;
            if value > 9 {
                value -= 9;
            }
        }
        sum += value;
        double = !double;
    }
    sum.is_multiple_of(10)
}

pub(super) fn is_valid_bearer_token(value: &str) -> bool {
    value
        .split_once(char::is_whitespace)
        .map(|(_, token)| token.trim().len() >= 20)
        .unwrap_or(false)
}

pub(super) fn is_valid_named_token(value: &str) -> bool {
    value
        .split_once([':', '='])
        .map(|(_, token)| {
            let token = token.trim().trim_matches(['\'', '"']);
            token.len() >= 20 && token.chars().any(|ch| ch.is_ascii_digit())
        })
        .unwrap_or(false)
}

pub(super) fn is_valid_jwt_like(value: &str) -> bool {
    let parts = value.split('.').collect::<Vec<_>>();
    parts.len() == 3
        && parts.iter().all(|part| {
            part.len() >= 10
                && part
                    .chars()
                    .all(|ch| ch.is_ascii_alphanumeric() || ch == '_' || ch == '-')
        })
}

pub(super) fn is_strict_high_entropy_token(value: &str) -> bool {
    if value.len() < 32 || looks_like_existing_sentinel(value) {
        return false;
    }
    let mut classes = 0;
    classes += value.chars().any(|ch| ch.is_ascii_lowercase()) as u8;
    classes += value.chars().any(|ch| ch.is_ascii_uppercase()) as u8;
    classes += value.chars().any(|ch| ch.is_ascii_digit()) as u8;
    classes += value.chars().any(|ch| matches!(ch, '_' | '-')) as u8;
    classes >= 3 && shannon_entropy(value) >= 4.0
}

pub(super) fn shannon_entropy(value: &str) -> f64 {
    let mut counts = HashMap::<u8, usize>::new();
    for byte in value.bytes() {
        *counts.entry(byte).or_default() += 1;
    }
    let len = value.len() as f64;
    counts
        .values()
        .map(|count| {
            let probability = *count as f64 / len;
            -probability * probability.log2()
        })
        .sum()
}

pub(super) fn looks_like_existing_sentinel(value: &str) -> bool {
    SENTINEL_REGEX.is_match(value)
}

pub(super) fn sentinel_matches_rule_label(
    namespace: &str,
    rule_label: &str,
    sentinel: &str,
) -> bool {
    if !full_sentinel_match(sentinel) {
        return false;
    }
    sentinel
        .strip_prefix('<')
        .and_then(|value| value.strip_suffix('>'))
        .and_then(|value| {
            let mut parts = value.split(':');
            let actual_namespace = parts.next()?;
            let actual_rule = parts.next()?;
            let digest = parts.next()?;
            (parts.next().is_none()).then_some((actual_namespace, actual_rule, digest))
        })
        .is_some_and(|(actual_namespace, actual_rule, _)| {
            actual_namespace == namespace && actual_rule == rule_label
        })
}

pub(super) fn full_sentinel_match(value: &str) -> bool {
    SENTINEL_REGEX
        .find(value)
        .is_some_and(|matched| matched.start() == 0 && matched.end() == value.len())
}

pub(super) fn normalize_redaction_value(kind: Option<RedactionKind>, value: &str) -> String {
    match kind {
        Some(RedactionKind::Email) => value.trim().to_ascii_lowercase(),
        Some(RedactionKind::ChinaMobile)
        | Some(RedactionKind::ChinaLandline)
        | Some(RedactionKind::Phone)
        | Some(RedactionKind::PaymentCard) => digits_only(value),
        Some(RedactionKind::AccessToken) | Some(RedactionKind::SecretKey) => value
            .split_once([':', '='])
            .map(|(_, token)| token.trim().trim_matches(['\'', '"']).to_string())
            .unwrap_or_else(|| value.trim().to_string()),
        Some(RedactionKind::BearerToken) => value
            .split_once(char::is_whitespace)
            .map(|(_, token)| token.trim().to_string())
            .unwrap_or_else(|| value.trim().to_string()),
        _ => value.trim().to_string(),
    }
}

pub(super) fn candidate_priority(kind: Option<RedactionKind>, fallback_priority: u16) -> u16 {
    match kind {
        Some(RedactionKind::Email) => 10,
        Some(RedactionKind::ChinaMobile) => 20,
        Some(RedactionKind::ChinaLandline) => 21,
        Some(RedactionKind::Phone) => 30,
        Some(RedactionKind::ChinaResidentId) => 40,
        Some(RedactionKind::PaymentCard) => 50,
        Some(RedactionKind::Ipv4) => 60,
        Some(RedactionKind::Ipv6) => 65,
        Some(RedactionKind::AnthropicKey) => 70,
        Some(RedactionKind::OpenAiKey) => 80,
        Some(RedactionKind::GitHubToken) => 90,
        Some(RedactionKind::SlackToken) => 100,
        Some(RedactionKind::AwsKey) => 110,
        Some(RedactionKind::BearerToken) => 115,
        Some(RedactionKind::AccessToken) => 116,
        Some(RedactionKind::SecretKey) => 117,
        Some(RedactionKind::Jwt) => 120,
        Some(RedactionKind::ApiKey) => 200,
        None => fallback_priority,
    }
}

pub(super) fn redaction_candidate_is_valid(kind: RedactionKind, value: &str) -> bool {
    match kind {
        RedactionKind::Email => value.contains('@'),
        RedactionKind::ChinaMobile => is_valid_cn_mobile(value),
        RedactionKind::ChinaLandline => is_valid_cn_landline(value),
        RedactionKind::Phone => is_valid_e164_phone(value),
        RedactionKind::ChinaResidentId => is_valid_cn_resident_id(value),
        RedactionKind::PaymentCard => is_valid_payment_card(value),
        RedactionKind::Ipv4 => value.parse::<Ipv4Addr>().is_ok(),
        RedactionKind::Ipv6 => value.parse::<Ipv6Addr>().is_ok(),
        RedactionKind::OpenAiKey
        | RedactionKind::AnthropicKey
        | RedactionKind::GitHubToken
        | RedactionKind::SlackToken
        | RedactionKind::AwsKey => true,
        RedactionKind::BearerToken => is_valid_bearer_token(value),
        RedactionKind::Jwt => is_valid_jwt_like(value),
        RedactionKind::AccessToken => is_valid_named_token(value),
        RedactionKind::SecretKey => is_valid_named_token(value),
        RedactionKind::ApiKey => is_strict_high_entropy_token(value),
    }
}

pub(super) fn normalized_value_cache_digest(normalized_value: &str) -> String {
    let digest = sha2::Sha256::digest(normalized_value.as_bytes());
    base32_no_pad(&digest[..HMAC96_BYTES])
}

pub(super) fn redaction_kinds_for_entity(entity: &str) -> impl Iterator<Item = RedactionKind> {
    match entity.trim().to_ascii_lowercase().as_str() {
        "email" => vec![RedactionKind::Email],
        "cn_phone" => vec![RedactionKind::ChinaMobile, RedactionKind::ChinaLandline],
        "global_phone" => vec![RedactionKind::Phone],
        "cn_id" => vec![RedactionKind::ChinaResidentId],
        "payment_card" => vec![RedactionKind::PaymentCard],
        "ipv4" => vec![RedactionKind::Ipv4],
        "ipv6" => vec![RedactionKind::Ipv6],
        "api_key" => vec![
            RedactionKind::OpenAiKey,
            RedactionKind::AnthropicKey,
            RedactionKind::GitHubToken,
            RedactionKind::SlackToken,
            RedactionKind::AwsKey,
            RedactionKind::ApiKey,
        ],
        "access_token" => vec![RedactionKind::AccessToken],
        "secret_key" => vec![RedactionKind::SecretKey],
        "bearer_token" => vec![RedactionKind::BearerToken],
        "jwt" => vec![RedactionKind::Jwt],
        _ => Vec::new(),
    }
    .into_iter()
}

pub(super) fn base32_no_pad(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
    let mut output = String::with_capacity((bytes.len() * 8).div_ceil(5));
    let mut bit_buffer = 0u32;
    let mut bit_count = 0u8;

    for byte in bytes {
        bit_buffer = (bit_buffer << 8) | u32::from(*byte);
        bit_count += 8;
        while bit_count >= 5 {
            bit_count -= 5;
            let index = ((bit_buffer >> bit_count) & 0x1f) as usize;
            output.push(ALPHABET[index] as char);
        }
    }

    if bit_count > 0 {
        let index = ((bit_buffer << (5 - bit_count)) & 0x1f) as usize;
        output.push(ALPHABET[index] as char);
    }

    output
}

pub(super) fn redacted_sentinel_debug(sentinel: &str) -> String {
    let (namespace, kind) = sentinel
        .strip_prefix('<')
        .and_then(|rest| rest.split_once(':'))
        .map(|(namespace, rest)| {
            let kind = rest
                .split_once(':')
                .map(|(kind, _)| kind)
                .unwrap_or("UNKNOWN");
            (namespace, kind)
        })
        .unwrap_or((DEFAULT_SENTINEL_NAMESPACE, "UNKNOWN"));
    format!("<{namespace}:{kind}:redacted>")
}

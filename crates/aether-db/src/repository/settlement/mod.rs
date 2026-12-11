pub use crate::contracts::repository::settlement::*;
pub use crate::postgres::SqlxSettlementRepository;

#[cfg(test)]
mod tests {
    use crate::contracts::repository::settlement::settlement_billing_status_for_usage_status;

    #[test]
    fn cancelled_usage_status_is_billable() {
        assert_eq!(
            settlement_billing_status_for_usage_status("completed"),
            "settled"
        );
        assert_eq!(
            settlement_billing_status_for_usage_status("cancelled"),
            "settled"
        );
        assert_eq!(settlement_billing_status_for_usage_status("failed"), "void");
    }
}

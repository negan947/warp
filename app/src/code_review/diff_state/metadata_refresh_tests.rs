use super::{Completion, MetadataRefresh};

#[test]
fn slow_refresh_coalesces_changes_into_one_follow_up() {
    let mut refresh = MetadataRefresh::default();
    let first = refresh.request(false).unwrap();
    for _ in 0..20 {
        assert_eq!(refresh.request(false), None);
    }
    assert_eq!(refresh.request(true), None);
    assert_eq!(refresh.request(false), None);
    assert_eq!(refresh.complete(first), Completion::Queued(true));
    let next = refresh.request(false).unwrap();
    assert_ne!(first, next);
    assert_eq!(refresh.complete(next), Completion::Idle);
}

#[test]
fn canceled_repository_results_cannot_finish_a_new_refresh() {
    let mut refresh = MetadataRefresh::default();
    let old = refresh.request(true).unwrap();
    refresh.request(true);
    refresh.cancel();
    let current = refresh.request(false).unwrap();
    assert_eq!(refresh.complete(old), Completion::Stale);
    assert_eq!(refresh.complete(current), Completion::Idle);
}

#[test]
fn closing_the_consumer_discards_queued_work() {
    let mut refresh = MetadataRefresh::default();
    let running = refresh.request(false).unwrap();
    refresh.request(true);
    refresh.cancel();
    assert_eq!(refresh.complete(running), Completion::Stale);
    let reopened = refresh.request(false).unwrap();
    assert_eq!(refresh.complete(reopened), Completion::Idle);
}

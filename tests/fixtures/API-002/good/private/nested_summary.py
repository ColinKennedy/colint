def test_tracker_decisions(hinted, plain):
    def summary(
        run: tuple[FakeDriver, TrackerState, list[TrackerEvent]],
    ) -> list[tuple[object, ...]]:
        return [(e.kind, e.message, e.changes, e.dropped) for e in run[2]]

    assert summary(hinted) == summary(plain)

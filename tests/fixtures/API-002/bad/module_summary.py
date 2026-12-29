def summary(
    run: tuple[FakeDriver, TrackerState, list[TrackerEvent]],
) -> list[tuple[object, ...]]:
    return [(e.kind, e.message, e.changes, e.dropped) for e in run[2]]

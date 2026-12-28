def statuses(player: Player) -> list[str]:
    return [step["status"] for step in player.state()]


def test_statuses() -> None:
    assert [] == statuses(make_player())
    assert ["done"] == statuses(make_finished_player())

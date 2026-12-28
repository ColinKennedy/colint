def test_first() -> None:
    def statuses(player: Player) -> list[str]:
        return [step["status"] for step in player.state()]

    assert [] == statuses(make_player())


def test_second() -> None:
    def statuses() -> list[str]:
        return []

    assert statuses() == statuses()

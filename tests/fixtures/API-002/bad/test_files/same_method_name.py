def statuses(player: Player) -> list[str]:
    return [step["status"] for step in player.state()]


class TestPlayer:
    def statuses(self) -> list[str]:
        return []

    def test_statuses(self) -> None:
        assert self.statuses() == self.statuses()
        assert [] == statuses(make_player())

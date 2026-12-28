class TestPlayer:
    def statuses(self, player: Player) -> list[str]:
        return [step["status"] for step in player.state()]

    def test_statuses(self) -> None:
        assert [] == self.statuses(make_player())
        assert ["done"] == self.statuses(make_finished_player())

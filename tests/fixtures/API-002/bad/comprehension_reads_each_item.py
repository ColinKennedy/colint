def statuses(player: Player) -> list[str]:
    return [step["status"] for step in player.state()["steps"]]

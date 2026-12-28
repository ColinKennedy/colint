def statuses(player: Player) -> tuple[str, ...]:
    steps = player.state()["steps"]

    return tuple(step["status"] for step in steps)

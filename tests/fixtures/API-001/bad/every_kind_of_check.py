def run(user, items, other):
    """Run everything."""
    if not user:
        return
    elif not items:
        return None
    else:
        if other:
            return

    if user.active:
        if user.name:
            work()

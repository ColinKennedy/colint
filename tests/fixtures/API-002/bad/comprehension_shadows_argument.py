def run(users: Users, name: Name, items: tuple[Item, ...]) -> None:
    show(name for name in items)
    use(users.find(name))

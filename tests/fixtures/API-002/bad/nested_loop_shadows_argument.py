def run(users: Users, name: Name) -> None:
    def show_all() -> None:
        for name in read_names():
            show(name)

    use(users.find(name))

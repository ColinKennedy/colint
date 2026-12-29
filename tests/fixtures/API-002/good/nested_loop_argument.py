def run(users: Users) -> None:
    def find_all() -> None:
        for name in read_names():
            use(users.find(name))

    find_all()

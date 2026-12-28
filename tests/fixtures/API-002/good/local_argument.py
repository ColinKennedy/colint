def run(users: Users) -> None:
    for name in read_names():
        use(users.find(name))

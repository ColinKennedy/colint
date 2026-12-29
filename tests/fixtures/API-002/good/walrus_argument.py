def run(users: Users) -> None:
    if key := read_key():
        use(users.find(key))

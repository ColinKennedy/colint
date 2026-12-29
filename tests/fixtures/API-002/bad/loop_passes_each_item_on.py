def show_users(group: Group) -> None:
    for user in group.get_users():
        show(user)

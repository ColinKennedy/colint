def show_names(group: Group) -> None:
    for user in group.get_users():
        print(user.name)

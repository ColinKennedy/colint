def show_names(group: Group) -> None:
    users = group.get_users()

    for index, user in users:
        print(index, user.get_name())

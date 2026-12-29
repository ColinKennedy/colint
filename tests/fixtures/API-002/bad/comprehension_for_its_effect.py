def show_names(group: Group) -> None:
    show([user.name for user in group.get_users()])

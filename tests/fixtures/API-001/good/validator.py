def validate_thing():
    if _SOMETHING:
        raise EnvironmentError("Something is wrong!")


def foo():
    validate_thing()
    more.lines()

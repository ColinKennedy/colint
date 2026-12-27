def _validate_thing():
    if _SOMETHING:
        raise EnvironmentError("Something is wrong!")


def foo():
    _validate_thing()
    more.lines()

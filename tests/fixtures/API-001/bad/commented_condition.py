def run(value, other):
    if (  # Explain.
        not value  # The value is missing.
        and check(
            other,
            "a  b",
        )
    ):
        return
    work()

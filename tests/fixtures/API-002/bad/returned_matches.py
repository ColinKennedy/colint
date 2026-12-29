def found(index: PhraseIndex, request: str) -> list[str] | None:
    matches = index.match(request)

    if matches is None:
        return None

    return [match.ref for match in matches]

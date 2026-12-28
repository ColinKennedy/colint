def normalize(text: str) -> str:
    return " ".join(text.casefold().split())

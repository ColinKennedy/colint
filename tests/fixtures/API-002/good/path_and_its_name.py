def show_file(path: Path) -> None:
    show(path.name, path.read_text())

from pathlib import Path

import pytest


@pytest.fixture(scope="module")
def artifact(tmp_path_factory: pytest.TempPathFactory) -> Path:
    return tmp_path_factory.mktemp("artifact")


@pytest.fixture(scope="module")
def index(library, tmp_path_factory: pytest.TempPathFactory):
    return build_index(library, tmp_path_factory.mktemp("index"))

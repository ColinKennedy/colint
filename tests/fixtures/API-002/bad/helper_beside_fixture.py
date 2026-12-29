import pytest


@pytest.fixture
def cache(tmp_path_factory):
    return tmp_path_factory.mktemp("cache")


def output(tmp_path_factory):
    return tmp_path_factory.mktemp("output")

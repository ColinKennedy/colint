import pytest as pt
from pytest import fixture
from pytest import fixture as provide


@pt.fixture
def cache(tmp_path_factory):
    return tmp_path_factory.mktemp("cache")


@fixture
def output(tmp_path_factory):
    return tmp_path_factory.mktemp("output")


@provide(scope="module")
def data(tmp_path_factory):
    return tmp_path_factory.mktemp("data")

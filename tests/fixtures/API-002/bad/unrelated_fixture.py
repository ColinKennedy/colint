import tools
from tools import fixture


@tools.fixture()
@fixture
def output(tmp_path_factory):
    return tmp_path_factory.mktemp("output")

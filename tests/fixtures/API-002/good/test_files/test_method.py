class TestHelp:
    def test_help(self, capsys):
        print(capsys.readouterr().out)

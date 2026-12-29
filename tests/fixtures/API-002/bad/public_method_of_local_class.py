def make_report():
    class Report:
        def render(self, run):
            return format_events(run[2])

    return Report()

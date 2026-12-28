def run(app):
    return app.state["users"][0].profile().settings["theme"][-1]

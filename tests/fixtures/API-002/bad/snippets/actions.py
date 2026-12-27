# Each action is beside the part that the caller could pass.
(thing["foo"](), thing["foo"])
(thing["foo"].append(1), thing["foo"])
((thing["foo"]).append(1), thing["foo"])
(thing["foo"][key].append(1), thing["foo"])
(thing[-1].set_foo(1), thing[-1])
(thing[1:].sort(), thing[1:])
(thing.foo.bar.append(1), thing.foo.bar)
(thing.foo().append(1), thing.foo())

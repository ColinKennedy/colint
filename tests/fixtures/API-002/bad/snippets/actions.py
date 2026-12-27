# The caller could pass the part that is acted on.
thing["foo"]()
thing["foo"].append(1)
(thing["foo"]).append(1)
thing["foo"][key].append(1)
thing[-1].set_foo(1)
thing[1:].sort()
thing.foo.bar.append(1)
thing.foo().append(1)

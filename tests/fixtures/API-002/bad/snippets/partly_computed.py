# Each lookup is beside the hard-coded part that the caller could pass.
(thing["foo"][key], thing["foo"])
(thing["foo"][key:], thing["foo"])
(thing["foo"][:], thing["foo"])
(thing[1:][key], thing[1:])
(thing.foo.bar[key], thing.foo.bar)
(thing.foo()[key], thing.foo())
(thing["foo"][key]["bar"], thing["foo"])

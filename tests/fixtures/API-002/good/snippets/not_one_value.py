# The whole object, or a plain attribute.
thing
thing()
thing.foo
(thing.foo)

# The key may only be known inside of the function.
thing[key]
thing[-key]
thing[key.name]
thing[key()]
thing[key + 1]
thing[0, key]
thing[f"{key}"]
thing[key]["foo"]
thing[key].foo.bar()
thing.foo[key]
thing[key:]
thing[:key]
thing[1:key]
thing[::key]
thing[1:-key]
thing[:, key]
thing.foo[key:]

# A full slice is still everything.
thing[:]
thing[::]
thing[:, :]
thing.foo[:]

# `thing` is the key, not the object.
other[thing]
other["foo"][thing]
other.thing[0]

# Different values.
(thing["foo"], thing["bar"])
(thing["foo"], thing)
thing["foo"][thing["bar"]]

# One key or index.
thing["foo"]
thing['foo']
thing[b"foo"]
thing["foo" "bar"]
thing[0]
thing[-1]
thing[1.5]
thing[True]
thing[None]
thing[0, -1]
thing[(0, 1)]
thing [ "foo" ]
thing[
    -1
]

# Hard-coded slices.
thing[1:]
thing[:-1]
thing[1:3]
thing[::2]
thing[::-1]
thing[ 1 : ]
thing[:, 0]
thing.foo[1:]
thing["foo"][1:]
thing[1:][0]["foo"]

# Nested keys and indices.
thing["foo"]["bar"]
thing["foo"][-1]
thing[-1]["foo"]
thing[0][1]["foo"][-1]
(thing["foo"])["bar"]
thing["foo"][
    "bar"
][
    -1
]

# Nested attributes.
thing.foo.bar
thing.foo.bar.fizz
thing . foo . bar

# Mixtures.
thing.foo["bar"]
thing.foo[-1]
thing["foo"].bar

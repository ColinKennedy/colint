# Different spellings of one lookup.
(thing["foo"], thing['foo'])
(thing["foo"], thing [ "foo" ])
(thing["foo"], thing["""foo"""])
(thing["foo"], (thing["foo"]))
(thing[b"foo"], thing[B'foo'])
(thing["foo"]["bar"], (thing["foo"])["bar"])
(
    thing["foo"][-1],
    thing[
        'foo'
    ][
        - 1
    ],
)
(thing[1:], thing[ 1 : ])
(thing.foo.bar, thing . foo . bar)

# One value that is then used in different ways.
(thing["foo"], thing["foo"][key])
(thing["foo"][key], thing["foo"][-key])
(thing["foo"], thing["foo"].upper())
(thing["foo"].upper(), thing["foo"].lower(key))
(thing["foo"](), thing["foo"](key)["bar"])
(thing.foo.bar.upper(), thing.foo.bar)

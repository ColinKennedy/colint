# Each lookup is beside the tidy version that the message shows.
(thing [ "foo" ], thing["foo"])
(
    thing[
        -1
    ],
    thing[-1],
)
(thing[ 1 : ], thing[1:])
((thing["foo"])["bar"], thing["foo"]["bar"])
(
    thing["foo"][
        "bar"
    ][
        -1
    ],
    thing["foo"]["bar"][-1],
)
(thing . foo . bar, thing.foo.bar)

# Two uses that look up different values.
(thing["0"], thing[0])
(thing["foo"], thing[b"foo"])
(thing["\n"], thing[r"\n"])
(thing["a\n"], thing["b\n"])
(thing["foo"], thing["Foo"])
(thing[""], thing[" "])
(thing[1], thing[-1])
(thing[0], thing[0,])
(thing[1:], thing[:1])
(thing[1:2], thing[1::2])
(thing["foo"]["bar"], thing["foo"])
(thing["foo"]["bar"], thing["foo"]["fizz"])
(thing["foo"]["bar"], thing["bar"]["foo"])
(thing["foo"]["bar"], thing["foo"].bar)
(thing.foo.bar, thing.foo.fizz)

# Each call may return something else.
(thing.foo(), thing.foo())
(thing.foo(1), thing.foo(1))
(thing.foo.bar(), thing.foo.bar())
(thing.foo()["bar"], thing.foo()["bar"])

# The same use, but not of a hard-coded value.
(thing, thing)
(thing.foo, thing.foo)
(thing[key], thing[key])
(thing[key:], thing[key:])
(thing[:], thing[:])

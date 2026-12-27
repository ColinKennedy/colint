def public(thing):
    return thing.value()

def _private(thing):
    return thing.value()

class _PrivateClass:
    def public_method(self, thing):
        return thing.value()

class PublicClass:
    def _private_method(self, thing):
        return thing.value()

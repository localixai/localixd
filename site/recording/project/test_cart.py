from cart import total

assert total([10, 20]) == 30
assert total([10, 20], discount=10) == 27, total([10, 20], discount=10)
print("ok")

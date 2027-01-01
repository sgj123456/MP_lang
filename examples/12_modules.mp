// Modules: import relative to the script directory and access exported bindings
import "lib_math.mp" as math

print("math version:", math.version)
print("add:", math.add(2, 3))
print("square:", math.square(4))

let p = math.Point(3, 4)
print("point sum:", p.x + p.y)

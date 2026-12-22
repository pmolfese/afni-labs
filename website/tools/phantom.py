"""Write an original float32 NIfTI test volume with known background and islands."""
import math
from pathlib import Path
import struct

dims = (48, 48, 24)


def intensity(i, j, k):
    # Bilateral lobes, a smooth left-right bias, and lower-contrast outer layers.
    x, y, z = (i - 23.5) / 18.0, (j - 23.5) / 20.0, (k - 11.5) / 10.0
    r = ((abs(x) - .29) / .69) ** 2 + y*y + z*z
    field = 1 + .30*x - .10*y
    noise = (17*i + 23*j + 13*k) % 9 - 4
    if (i-4)**2 + (j-8)**2 + (k-12)**2 <= 6:
        return 117  # bright, disconnected
    if r > 1.12:
        return 0
    if r > 1:
        return 9 + noise
    if ((abs(x)-.27)/.12)**2 + ((y-.06)/.33)**2 + (z/.31)**2 < 1:
        return 0  # enclosed pockets
    folds = math.sin(i*.8 + j*.33) * math.cos(j*.66 - z)
    tissue = 52 if r > .76 + .10*folds else 85 if r > .43 + .11*folds else 110
    return round(field * tissue + noise)


header = bytearray(352)
struct.pack_into('<i', header, 0, 348)
struct.pack_into('<8h', header, 40, 3, *dims, 1, 1, 1, 1)
struct.pack_into('<hh', header, 70, 16, 32)
struct.pack_into('<8f', header, 76, 1, 2, 2, 2, 1, 1, 1, 1)
struct.pack_into('<ff', header, 108, 352, 1)
header[123] = 2  # millimetres
struct.pack_into('<h', header, 254, 1)
struct.pack_into('<12f', header, 280, 2, 0, 0, -47, 0, 2, 0, -47, 0, 0, 2, -23)
header[344:348] = b'n+1\0'
nx, ny, nz = dims
values = bytes(intensity(i, j, k) for k in range(nz) for j in range(ny) for i in range(nx))
path = Path(__file__).resolve().parents[1] / "fixtures/phantom.nii"
path.parent.mkdir(exist_ok=True)
path.write_bytes(header + struct.pack(f'<{len(values)}f', *values))

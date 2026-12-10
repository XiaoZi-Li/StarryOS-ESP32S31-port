#!/usr/bin/env python3
"""Build the 12-byte kernel size/CRC manifest for the ESP32-S31 loader.

The stock s31-linux-loader reads this manifest from the last 12 bytes of the
`linux` partition:

    struct kernel_size_manifest {
        uint32_t magic;        /* 'SIZE' = 0x455A4953 */
        uint32_t image_size;
        uint32_t image_crc32;  /* zlib CRC32 (esp_rom_crc32_le) */
    };

Usage:
    s31_manifest.py <image.bin> <manifest.bin>
"""
import struct
import sys
import zlib

MAGIC = 0x455A4953  # "SIZE", little-endian


def main() -> int:
    if len(sys.argv) != 3:
        print(__doc__)
        return 2
    image_path, out_path = sys.argv[1], sys.argv[2]
    data = open(image_path, "rb").read()
    crc = zlib.crc32(data) & 0xFFFFFFFF
    manifest = struct.pack("<III", MAGIC, len(data), crc)
    with open(out_path, "wb") as f:
        f.write(manifest)
    print(f"image={image_path} size=0x{len(data):x} crc32=0x{crc:08x}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

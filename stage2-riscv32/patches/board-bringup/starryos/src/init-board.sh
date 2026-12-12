#!/bin/sh

export HOME=/root
export PATH=/bin:/sbin:/usr/bin:/usr/sbin

echo "Welcome to Starry OS on ESP32-S31 (riscv32)!"
echo

if [ -x /bin/start-services ]; then
    /bin/sh /bin/start-services
fi

exec /bin/sh

# Packet.dll compatibility shim

`Packet.dll` in a Blur Online release is **not** Npcap. It is a ~10 KB shim
built from `packet_stub.c` in this directory.

## Why

`easytier-core.exe` (upstream EasyTier 2.6.4, Windows x86-64) has a static
import of eleven `Packet*` functions from Npcap's `Packet.dll`, because the
pnet datalink crate is linked into the binary:

```
PacketGetAdapterNames  PacketSendPacket      PacketSetBuff
PacketSetMinToCopy    PacketReceivePacket   PacketOpenAdapter
PacketCloseAdapter    PacketSetHwFilter     PacketAllocatePacket
PacketFreePacket      PacketInitPacket
```

Windows loads every statically imported DLL before `main`, so the program
cannot start if `packet.dll` is missing. Blur Online does not use the code
path behind this API (pnet's WinPcap/WinDivert fake-TCP transport), and
Npcap's licence forbids redistribution without an OEM agreement. The shim
satisfies the loader and makes the unused pcap fallback return "unavailable"
instead of crashing.

On Windows, EasyTier enumerates interfaces through `GetAdaptersAddresses`
(the `network-interface` crate) and only falls back to pnet if that fails,
so normal operation does not touch this DLL.

## Build

```sh
x86_64-w64-mingw32-gcc -O2 -shared \
  -o Packet.dll packet_stub.c \
  -Wl,--no-insert-timestamp
```

The resulting DLL is placed next to `easytier-core.exe` inside the bundled
runtime. It is not installed system-wide and does not replace a real Npcap
installation outside this application folder.

## Licensing

The shim is original code, MIT licensed with the rest of Blur Online. No
Npcap code or binary is included or required.

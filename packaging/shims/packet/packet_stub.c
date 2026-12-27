/*
 * packet.dll compatibility shim for Blur Online.
 *
 * Why this exists
 * ---------------
 * Upstream EasyTier 2.6.4 for Windows links pnet_datalink, which statically
 * imports eleven functions from Npcap's Packet.dll (see the import table of
 * easytier-core.exe). Windows refuses to load an executable whose statically
 * imported DLL is missing, even though Blur Online never enables the feature
 * that uses this API (pnet's WinPcap/WinDivert fake-TCP transport).
 *
 * Npcap's licence forbids redistribution without a commercial OEM agreement,
 * so Blur Online does not ship Npcap. On Windows, EasyTier enumerates network
 * interfaces through the `network-interface` crate (GetAdaptersAddresses) and
 * only falls back to pnet if that fails. This shim lets the loader start the
 * program and makes the unused fallback fail cleanly instead of crashing.
 *
 * It is not a packet capture driver, does not touch the network, and is only
 * visible to processes started from this folder.
 *
 * Build: see README.md in this directory.
 */

#include <windows.h>

#define PACKET_API __declspec(dllexport)
#define PACKET_CALL __cdecl

typedef void *LPADAPTER;
typedef void *LPPACKET;

PACKET_API BOOLEAN PACKET_CALL PacketGetAdapterNames(PCHAR buffer, PULONG size) {
    (void)buffer;
    if (size) {
        *size = 0;
    }
    return FALSE;
}

PACKET_API BOOLEAN PACKET_CALL PacketSendPacket(LPADAPTER adapter, LPPACKET packet, BOOLEAN sync) {
    (void)adapter;
    (void)packet;
    (void)sync;
    return FALSE;
}

PACKET_API BOOLEAN PACKET_CALL PacketReceivePacket(LPADAPTER adapter, LPPACKET packet, BOOLEAN sync) {
    (void)adapter;
    (void)packet;
    (void)sync;
    return FALSE;
}

PACKET_API LPPACKET PACKET_CALL PacketAllocatePacket(void) {
    return NULL;
}

PACKET_API void PACKET_CALL PacketInitPacket(LPPACKET packet, PVOID buffer, UINT length) {
    (void)packet;
    (void)buffer;
    (void)length;
}

PACKET_API void PACKET_CALL PacketFreePacket(LPPACKET packet) {
    (void)packet;
}

PACKET_API LPADAPTER PACKET_CALL PacketOpenAdapter(PCHAR name) {
    (void)name;
    return NULL;
}

PACKET_API void PACKET_CALL PacketCloseAdapter(LPADAPTER adapter) {
    (void)adapter;
}

PACKET_API BOOLEAN PACKET_CALL PacketSetHwFilter(LPADAPTER adapter, ULONG filter) {
    (void)adapter;
    (void)filter;
    return FALSE;
}

PACKET_API BOOLEAN PACKET_CALL PacketSetMinToCopy(LPADAPTER adapter, int bytes) {
    (void)adapter;
    (void)bytes;
    return FALSE;
}

PACKET_API BOOLEAN PACKET_CALL PacketSetBuff(LPADAPTER adapter, int bytes) {
    (void)adapter;
    (void)bytes;
    return FALSE;
}

BOOL WINAPI DllMain(HINSTANCE instance, DWORD reason, LPVOID reserved) {
    (void)instance;
    (void)reason;
    (void)reserved;
    return TRUE;
}

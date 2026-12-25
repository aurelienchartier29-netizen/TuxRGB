// Test of patches/0008-smbus-memory-modules-write-guard.patch, see
// spd-guard.sh: OpenRGB's own SMBus and SPD code, on a fake memory bus whose
// SPD chips really change when they are written.
#include <cstdio>
#include <cstring>
#include <map>
#include <vector>
#include "i2c_smbus.h"
#include "SPDDetector.h"
#include "SPDWrapper.h"
#include "pci_ids.h"

struct Stick { bool ddr5; unsigned char mem[1024]; int page; bool bad_first_read; int refused_hw; };

class FakeBus : public i2c_smbus_interface
{
public:
    std::map<int, Stick> sticks;
    int page = 0;                 // DDR4: shared by every stick
    int writes = 0;
    std::vector<int> other;       // writes that reached another address
    FakeBus(int ven, int dev) { info.pci_vendor = ven; info.pci_device = dev; info.bus_id = 999; }

    s32 i2c_smbus_xfer(u8 addr, char rw, u8 cmd, int size, i2c_smbus_data* data) override
    {
        if(addr == 0x36 || addr == 0x37) { page = addr - 0x36; return 0; }
        auto it = sticks.find(addr);
        if(it == sticks.end()) { if(rw == I2C_SMBUS_WRITE) { other.push_back(addr); return 0; } return -1; }
        Stick& s = it->second;
        if(rw == I2C_SMBUS_READ)
        {
            if(s.ddr5)
            {
                if(cmd >= 0x80) data->byte = s.mem[(s.page * 128 + (cmd - 0x80)) % 1024];
                else if(cmd == 0x00) data->byte = 0x51;
                else if(cmd == 0x01) data->byte = 0x18;
                else if(cmd == 0x0B) data->byte = s.page;
                else data->byte = 0;
                return 0;
            }
            data->byte = s.mem[(page * 256 + cmd) % 512];
            if(cmd == 0 && s.bad_first_read) { s.bad_first_read = false; data->byte = 0xFF; }
            return 0;
        }
        if(size == I2C_SMBUS_BYTE_DATA)
        {
            if(s.ddr5) { if(cmd == 0x0B) s.page = data->byte & 7; else { s.mem[cmd] = data->byte; writes++; } }
            else { s.mem[(page * 256 + cmd) % 512] = data->byte; writes++; }
        }
        else { s.mem[cmd] ^= 0xFF; writes++; }
        return 0;
    }
    s32 i2c_xfer(u8 addr, char rw, int*, u8*) override
    {
        if(rw == I2C_SMBUS_WRITE) { if(sticks.count(addr)) { sticks[addr].mem[0] ^= 0xFF; writes++; } else other.push_back(addr); }
        return 0;
    }
};

static Stick ddr4(unsigned char first)
{
    Stick s{}; s.ddr5 = false;
    s.mem[0] = first; s.mem[1] = 0x12; s.mem[2] = 0x0C; s.mem[3] = 0x02; s.mem[0x0B] = 0x03;   // 1.2 V
    s.mem[0x140] = 0x04; s.mem[0x141] = 0xCD;                                                  // G.Skill
    memcpy(&s.mem[0x149], "F4-3600C16-16GTZN   ", 20);
    return s;
}
static Stick ddr5(int page)
{
    Stick s{}; s.ddr5 = true; s.page = page;
    s.mem[0] = 0x30; s.mem[2] = 0x12; s.mem[0x200] = 0x04; s.mem[0x201] = 0xCD;
    memcpy(&s.mem[0x209], "F5-6000J3038F16G", 16);
    return s;
}

static int failures = 0;
static void check(bool ok, const char* what) { printf("  %s %s\n", ok ? "ok  " : "FAIL", what); if(!ok) failures++; }

static void detect(const char* name, FakeBus& bus, int expected_type, bool expect_found)
{
    printf("%s\n", name);
    std::map<int, Stick> before = bus.sticks;
    SPDMemoryType type = SPD_RESERVED;
    int found = 0;
    for(uint8_t a = 0x50; a < 0x58; a++)
    {
        SPDDetector spd(&bus, a, type);
        if(spd.is_valid()) { SPDWrapper w(spd); type = spd.memory_type(); if(w.jedec_id() != 0) found++; }
    }
    bool same = true;
    for(auto& [a, s] : bus.sticks) if(memcmp(s.mem, before[a].mem, sizeof(s.mem)) != 0) same = false;
    check(same, "the SPD contents did not change");
    check(bus.writes == 0, "no write reached an SPD chip");
    if(expect_found) { check(found == (int)bus.sticks.size(), "every module is read"); check((int)type == expected_type, "right memory type"); }
}

int main()
{
    { FakeBus b(AMD_VEN, AMD_FCH_SMBUS_DEV); b.sticks[0x50] = ddr4(0x23); b.sticks[0x52] = ddr4(0x23); detect("Ordinary DDR4 (first byte 0x23)", b, SPD_DDR4_SDRAM, true); }
    { FakeBus b(AMD_VEN, AMD_FCH_SMBUS_DEV); b.sticks[0x50] = ddr4(0x24); detect("DDR4 whose first byte is 0x24", b, 0, false); }
    { FakeBus b(AMD_VEN, AMD_FCH_SMBUS_DEV); b.sticks[0x50] = ddr4(0x23); b.sticks[0x50].bad_first_read = true; detect("Ordinary DDR4, one single bad read", b, 0, false); }
    { FakeBus b(AMD_VEN, AMD_FCH_SMBUS_DEV); b.sticks[0x51] = ddr5(0); b.sticks[0x53] = ddr5(0); detect("DDR5", b, SPD_DDR5_SDRAM, true); }
    { FakeBus b(AMD_VEN, AMD_FCH_SMBUS_DEV); b.sticks[0x51] = ddr5(5); detect("DDR5 left on another page", b, SPD_DDR5_SDRAM, true); }
    printf("Any driver writing to a wrong address\n");
    {
        FakeBus b(AMD_VEN, AMD_FCH_SMBUS_DEV); b.sticks[0x50] = ddr4(0x23); b.sticks[0x51] = ddr5(0);
        u8 block[4] = {1,2,3,4};
        for(int a : {0x50, 0x51})
        {
            check(b.i2c_smbus_write_byte_data(a, 0x20, 1) < 0, "byte");
            check(b.i2c_smbus_write_byte_data(a, 0x0B, 0x08) < 0, "DDR5 addressing mode");
            check(b.i2c_smbus_write_byte(a, 1) < 0, "single byte");
            check(b.i2c_smbus_write_word_data(a, 0x20, 1) < 0, "word");
            check(b.i2c_smbus_write_block_data(a, 0x20, 4, block) < 0, "block");
            check(b.i2c_smbus_write_i2c_block_data(a, 0x20, 4, block) < 0, "I2C block");
            check(b.i2c_smbus_write_quick(a, I2C_SMBUS_WRITE) < 0, "write probe");
            check(b.i2c_write_block(a, 4, block) < 0, "raw block");
        }
        check(b.i2c_smbus_write_byte_data(0x50, 0x0B, 0) < 0, "the \"DDR5 page\" of a DDR4 module");
        check(b.i2c_smbus_write_byte_data(0x51, 0x0B, 2) == 0, "the page of a real DDR5 module: allowed");
        for(int a = 0x30; a <= 0x35; a++) check(b.i2c_smbus_write_byte_data(a, 0, 0) < 0, "SPD lock command");
        for(int a = 0x48; a <= 0x4D; a++) check(b.i2c_smbus_write_byte_data(a, 0, 0) < 0, "power chip of a DDR5 module");
        check(b.writes == 0 && b.other.empty(), "nothing went through");
        for(int a : {0x18, 0x20, 0x27, 0x28, 0x39, 0x40, 0x4E, 0x4F, 0x58, 0x60, 0x67, 0x68, 0x6A, 0x70, 0x77}) b.i2c_smbus_write_byte_data(a, 1, 1);
        check(b.other.size() == 15, "the RGB controllers are still reached");
        FakeBus gpu(AMD_GPU_VEN, 0x73BF); gpu.i2c_smbus_write_byte_data(0x55, 1, 1); gpu.i2c_smbus_write_byte_data(0x49, 1, 1);
        FakeBus nv(NVIDIA_VEN, 0x2684);   nv.i2c_smbus_write_byte_data(0x50, 1, 1);
        check(gpu.other.size() == 2 && nv.other.size() == 1, "the buses of graphics cards are left alone");
        FakeBus unknown(-1, -1); check(unknown.i2c_smbus_write_byte_data(0x50, 0x20, 1) < 0, "unknown bus: protected");
    }
    printf("%s\n", failures ? "=> FAILED" : "=> all good");
    return failures != 0;
}

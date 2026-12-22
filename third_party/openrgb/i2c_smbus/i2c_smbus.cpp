/*---------------------------------------------------------*\
| i2c_smbus.cpp                                             |
|                                                           |
|   Device-independent i2c/SMBus communication functions    |
|                                                           |
|   Adam Honse (CalcProgrammer1)                08 Aug 2018 |
|   Portions based on Linux source code                     |
|                                                           |
|   This file is part of the OpenRGB project                |
|   SPDX-License-Identifier: GPL-2.0-or-later               |
|                                                           |
|   Modified by TuxRGB: writes to the SPD chips refused     |
\*---------------------------------------------------------*/

#include "i2c_smbus.h"
#include "LogManager.h"
#include "pci_ids.h"
#include <chrono>
#include <string.h>

#ifdef WIN32
#include <Windows.h>
#else
#include <unistd.h>
#endif

i2c_smbus_interface::i2c_smbus_interface()
{
    info.port_id                = -1;
    info.pci_device             = -1;
    info.pci_vendor             = -1;
    info.pci_subsystem_device   = -1;
    info.pci_subsystem_vendor   = -1;
    info.bus_id                 = -1;
}

i2c_smbus_interface::~i2c_smbus_interface()
{
}

s32 i2c_smbus_interface::i2c_smbus_write_quick(u8 addr, u8 value)
{
    return i2c_smbus_xfer_call(addr, value, 0, I2C_SMBUS_QUICK, NULL);
}

s32 i2c_smbus_interface::i2c_smbus_read_byte(u8 addr)
{
    i2c_smbus_data data;
    if (i2c_smbus_xfer_call(addr, I2C_SMBUS_READ, 0, I2C_SMBUS_BYTE, &data))
    {
        return -1;
    }
    else
    {
        return data.byte;
    }
}

s32 i2c_smbus_interface::i2c_smbus_write_byte(u8 addr, u8 value)
{
    return i2c_smbus_xfer_call(addr, I2C_SMBUS_WRITE, value, I2C_SMBUS_BYTE, NULL);
}

s32 i2c_smbus_interface::i2c_smbus_read_byte_data(u8 addr, u8 command)
{
    i2c_smbus_data data;
    if (i2c_smbus_xfer_call(addr, I2C_SMBUS_READ, command, I2C_SMBUS_BYTE_DATA, &data))
    {
        return -1;
    }
    else
    {
        return data.byte;
    }
}

s32 i2c_smbus_interface::i2c_smbus_write_byte_data(u8 addr, u8 command, u8 value)
{
    i2c_smbus_data data;
    data.byte = value;
    return i2c_smbus_xfer_call(addr, I2C_SMBUS_WRITE, command, I2C_SMBUS_BYTE_DATA, &data);
}

s32 i2c_smbus_interface::i2c_smbus_read_word_data(u8 addr, u8 command)
{
    i2c_smbus_data data;
    if (i2c_smbus_xfer_call(addr, I2C_SMBUS_READ, command, I2C_SMBUS_WORD_DATA, &data))
    {
        return -1;
    }
    else
    {
        return data.word;
    }
}

s32 i2c_smbus_interface::i2c_smbus_write_word_data(u8 addr, u8 command, u16 value)
{
    i2c_smbus_data data;
    data.word = value;
    return i2c_smbus_xfer_call(addr, I2C_SMBUS_WRITE, command, I2C_SMBUS_WORD_DATA, &data);
}

s32 i2c_smbus_interface::i2c_smbus_read_block_data(u8 addr, u8 command, u8 *values)
{
    i2c_smbus_data data;
    if (i2c_smbus_xfer_call(addr, I2C_SMBUS_READ, command, I2C_SMBUS_BLOCK_DATA, &data))
    {
        return -1;
    }
    else
    {
        memcpy(values, &data.block[1], data.block[0]);
        return data.block[0];
    }
}

s32 i2c_smbus_interface::i2c_smbus_write_block_data(u8 addr, u8 command, u8 length, const u8 *values)
{
    i2c_smbus_data data;
    if (length > I2C_SMBUS_BLOCK_MAX)
    {
        length = I2C_SMBUS_BLOCK_MAX;
    }
    data.block[0] = length;
    memcpy(&data.block[1], values, length);
    return i2c_smbus_xfer_call(addr, I2C_SMBUS_WRITE, command, I2C_SMBUS_BLOCK_DATA, &data);
}

s32 i2c_smbus_interface::i2c_smbus_read_i2c_block_data(u8 addr, u8 command, u8 length, u8 *values)
{
    i2c_smbus_data data;
    if (length > I2C_SMBUS_BLOCK_MAX)
    {
        length = I2C_SMBUS_BLOCK_MAX;
    }
    data.block[0] = length;
    if (i2c_smbus_xfer_call(addr, I2C_SMBUS_READ, command, I2C_SMBUS_I2C_BLOCK_DATA, &data))
    {
        return -1;
    }
    else
    {
        memcpy(values, &data.block[1], data.block[0]);
        return data.block[0];
    }
}

s32 i2c_smbus_interface::i2c_smbus_write_i2c_block_data(u8 addr, u8 command, u8 length, const u8 *values)
{
    i2c_smbus_data data;
    if (length > I2C_SMBUS_BLOCK_MAX)
    {
        length = I2C_SMBUS_BLOCK_MAX;
    }
    data.block[0] = length;
    memcpy(&data.block[1], values, length);
    return i2c_smbus_xfer_call(addr, I2C_SMBUS_WRITE, command, I2C_SMBUS_I2C_BLOCK_DATA, &data);
}

/*---------------------------------------------------------*\
| Added by TuxRGB, 2026-12-21: protection of the memory     |
| modules.                                                  |
|                                                           |
| Every transfer of every driver goes through the two       |
| functions below. On the system's SMBus, the bus the       |
| memory sits on, they refuse what could damage a module,   |
| whoever asks for it and whatever the reason (wrong        |
| address, wrong guess during the detection, bug):          |
|                                                           |
| - 0x50-0x57, the SPD chips: every write, except the page  |
|   register of a chip that answers as a DDR5 SPD hub (it   |
|   is not stored, and needed to read the chip). On DDR4    |
|   the same register number is a byte of the module's      |
|   identity: the DDR5 detection could write there when a   |
|   DDR4 module does not start with the usual 0x23, or when |
|   that byte is misread once.                              |
| - 0x30-0x35, the commands that lock or unlock the SPD.    |
|   0x36 and 0x37 only select a page of the DDR4 SPD.       |
| - 0x48-0x4D, the power chips of DDR5 modules (0x4E and    |
|   0x4F are ASUS Aura controllers).                        |
|                                                           |
| No RGB controller of a module or a motherboard uses these |
| addresses. Graphics cards have buses of their own, where  |
| some do: they are left alone.                             |
\*---------------------------------------------------------*/
bool i2c_smbus_interface::TuxRGBMemoryBus()
{
    if((info.pci_vendor == NVIDIA_VEN) || (info.pci_vendor == AMD_GPU_VEN))
    {
        return(false);
    }

    if(info.pci_vendor == INTEL_VEN)
    {
        /*-------------------------------------------------*\
        | Intel makes graphics cards too: only the SMBus of |
        | its chipsets                                      |
        \*-------------------------------------------------*/
        IF_DRAM_SMBUS(info.pci_vendor, info.pci_device)
        {
            return(true);
        }

        return(false);
    }

    return(true);
}

bool i2c_smbus_interface::TuxRGBIsDDR5Hub(u8 addr)
{
    /*-----------------------------------------------------*\
    | The two registers that name a DDR5 SPD hub (SPD5118), |
    | the same on every page. A DDR4 SPD never starts with  |
    | 0x51. Called with the bus locked.                     |
    \*-----------------------------------------------------*/
    i2c_smbus_data type;
    i2c_smbus_data revision;

    memset(&type, 0, sizeof(type));
    memset(&revision, 0, sizeof(revision));

    s32 type_ret = i2c_smbus_xfer(addr, I2C_SMBUS_READ, 0x00, I2C_SMBUS_BYTE_DATA, &type);
    std::this_thread::sleep_for(std::chrono::milliseconds(1));

    s32 revision_ret = i2c_smbus_xfer(addr, I2C_SMBUS_READ, 0x01, I2C_SMBUS_BYTE_DATA, &revision);
    std::this_thread::sleep_for(std::chrono::milliseconds(1));

    return((type_ret >= 0) && (revision_ret >= 0) && (type.byte == 0x51) && ((revision.byte & 0xEF) == 0x08));
}

bool i2c_smbus_interface::TuxRGBWriteAllowed(u8 addr, u8 command, int size, const i2c_smbus_data* data)
{
    bool spd        = (addr >= 0x50) && (addr <= 0x57);
    bool spd_lock   = (addr >= 0x30) && (addr <= 0x35);
    bool spd_page   = (addr == 0x36) || (addr == 0x37);
    bool power      = (addr >= 0x48) && (addr <= 0x4D);

    if((!spd && !spd_lock && !spd_page && !power) || !TuxRGBMemoryBus())
    {
        return(true);
    }

    if(spd_page)
    {
        return((size == I2C_SMBUS_BYTE) || (size == I2C_SMBUS_BYTE_DATA));
    }

    /*-----------------------------------------------------*\
    | Pages 0 to 7: a higher value would also change how    |
    | the chip is addressed                                 |
    \*-----------------------------------------------------*/
    return(spd && (size == I2C_SMBUS_BYTE_DATA) && (command == 0x0B) && (data != NULL) && (data->byte <= 7) && TuxRGBIsDDR5Hub(addr));
}

s32 i2c_smbus_interface::TuxRGBRefuse(u8 addr, u8 command)
{
    LOG_WARNING("[TuxRGB] Write to a memory module refused: bus %d, address 0x%02X, register 0x%02X", info.bus_id, addr, command);

    return(-1);
}

s32 i2c_smbus_interface::i2c_smbus_xfer_call(u8 addr, char read_write, u8 command, int size, i2c_smbus_data* data)
{
    i2c_smbus_xfer_mutex.lock();

    if((read_write == I2C_SMBUS_WRITE) && !TuxRGBWriteAllowed(addr, command, size, data))
    {
        i2c_smbus_xfer_mutex.unlock();

        return(TuxRGBRefuse(addr, command));
    }

    s32 i2c_ret = i2c_smbus_xfer(addr, read_write, command, size, data);

    i2c_smbus_xfer_mutex.unlock();

    return(i2c_ret);
}

s32 i2c_smbus_interface::i2c_xfer_call(u8 addr, char read_write, int* size, u8 *data)
{
    i2c_smbus_xfer_mutex.lock();

    if((read_write == I2C_SMBUS_WRITE) && !TuxRGBWriteAllowed(addr, 0, I2C_SMBUS_I2C_BLOCK_DATA, NULL))
    {
        i2c_smbus_xfer_mutex.unlock();

        return(TuxRGBRefuse(addr, 0));
    }

    s32 i2c_ret = i2c_xfer(addr, read_write, size, data);

    i2c_smbus_xfer_mutex.unlock();

    return(i2c_ret);
}

s32 i2c_smbus_interface::i2c_read_block(u8 addr, int* size, u8* data)
{
    return i2c_xfer_call(addr, I2C_SMBUS_READ, size, data);
}

s32 i2c_smbus_interface::i2c_write_block(u8 addr, int size, u8 *data)
{
    return i2c_xfer_call(addr, I2C_SMBUS_WRITE, &size, data);
}

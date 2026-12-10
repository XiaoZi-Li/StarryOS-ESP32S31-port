ENTRY(_start)
SECTIONS
{
    . = 0x50000000;
    .text : { *(.text) *(.text.*) }
    .rodata : { *(.rodata) *(.rodata.*) }
}

ENTRY(_start)

SECTIONS
{
    . = 0x40080000;

    .text : ALIGN(4096)
    {
        *(.text.boot)
        *(.text.vectors)
        *(.text.stubs)
        *(.text .text.*)
        *(.rodata .rodata.*)
    }

    .data : ALIGN(4096)
    {
        *(.data .data.*)
    }

    .bss (NOLOAD) : ALIGN(4096)
    {
        __bss_start = .;
        *(.bss .bss.*)
        *(COMMON)
        . = ALIGN(8);
        __bss_end = .;
    }

    . = ALIGN(4096);
    __image_end = .;

    /DISCARD/ :
    {
        *(.comment)
        *(.note*)
        *(.eh_frame*)
    }
}

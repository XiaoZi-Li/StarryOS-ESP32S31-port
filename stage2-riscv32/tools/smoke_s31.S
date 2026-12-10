    .section .text
    .globl _start
_start:
    /* 64-byte image header expected by the stock s31-linux-loader. */
    .word 0x0400006f
    .word 0
    .8byte 0
    .8byte 0x00100000
    .8byte 0
    .word 0x00000200
    .word 0
    .8byte 0
    .byte 0x52, 0x49, 0x53, 0x43, 0x56, 0, 0, 0
    .word 0x05435352
    .word 0
    .balign 64, 0

    .option norelax
    la      t0, msg
1:
    lbu     a0, 0(t0)
    beqz    a0, 2f
    call    putc
    addi    t0, t0, 1
    j       1b
2:
    j       2b

putc:
    li      t1, 0x2038a000
3:
    lw      t2, 0x1c(t1)
    srli    t2, t2, 16
    andi    t2, t2, 0xff
    li      t3, 0x7f
    bgeu    t2, t3, 3b
    sw      a0, 0(t1)
    ret

msg:
    .asciz "\r\nS31-SMOKE-OK\r\n"

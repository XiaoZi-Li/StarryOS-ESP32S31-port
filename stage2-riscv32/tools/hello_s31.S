    .section .text
    .globl _start
_start:
    li      a0, 1
    la      a1, msg
    li      a2, 26
    li      a7, 64          /* write */
    ecall

    li      a0, 0
    li      a7, 93          /* exit */
    ecall
1:
    j       1b

    .section .rodata
msg:
    .asciz "HELLO-FROM-S31-USERSPACE\n"

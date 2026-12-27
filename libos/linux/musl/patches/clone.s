.text
.global __clone
.hidden __clone
.type   __clone,@function
__clone:
	mov %rdi,%r11
	# R7: Linux clone flags are translated here to native THREAD_FORK_* attrs.
	# Allowed Linux bits: VM|FS|FILES|SIGHAND|THREAD|SYSVSEM|SETTLS|PARENT_SETTID|
	# CHILD_CLEARTID|DETACHED|CHILD_SETTID = 0x17d0f00; VM|THREAD required.
	mov %rdx,%rax
	and $0x17d0f00,%rax
	cmp %rdx,%rax
	jne 9f
	mov %rdx,%rax
	and $0x10100,%rax
	cmp $0x10100,%rax
	jne 9f
	xor %edi,%edi
	test $0x80000,%edx
	jz 1f
	or $1,%edi
1:	test $0x100000,%edx
	jz 2f
	or $2,%edi
2:	test $0x1000000,%edx
	jz 3f
	or $4,%edi
3:	test $0x200000,%edx
	jz 4f
	or $8,%edi
4:	mov %r8,%rdx
	mov %r9,%r8
	mov 8(%rsp),%r10
	mov %r11,%r9
	and $-16,%rsi
	sub $8,%rsi
	mov %rcx,(%rsi)
	xor %eax,%eax
	mov $48,%al
	syscall
	test %eax,%eax
	jnz 5f
	xor %ebp,%ebp
	pop %rdi
	call *%r9
	mov %eax,%edi
	call __prima_thread_exit
	ud2
5:	ret
9:	mov $-22,%eax
	ret

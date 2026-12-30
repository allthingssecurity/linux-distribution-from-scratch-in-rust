# uevent: devd --raw prints the kernel's messages about block devices as
# they come. A disk is plugged into the empty slot, then pulled out.
make_root
start_list "respawn sh"
make_data_disk
machine -drive if=none,id=data,file=build/data.img,format=raw <<'END'
expect / # 
send devd --raw block &\n
expect / # 
sleep 300
monitor device_add virtio-blk-pci,drive=data,id=disk1,bus=slot1
expect SEQNUM
sleep 500
monitor device_del disk1
expect SEQNUM
sleep 500
send \n
expect / # 
$ poweroff
END

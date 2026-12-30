# hotplug: init starts devd at boot, as /etc/start says. A disk is plugged
# in; devd links it by its label; we mount it, read it, and pull it out.
make_root
start_list "devd --coldplug" "devd &" "respawn sh"
make_data_disk
show cat build/root/etc/start
machine -drive if=none,id=data,file=build/data.img,format=raw <<'END'
expect / # 
sleep 1000
monitor device_add virtio-blk-pci,drive=data,id=disk1,bus=slot1
expect by-label/data
sleep 300
send \n
expect / # 
$ mount -t ext2 /dev/disk/by-label/data /mnt
$ ls -l /mnt
$ cat /mnt/readme.txt
$ umount /mnt
monitor device_del disk1
expect went away
sleep 300
send \n
expect / # 
$ ls /dev/disk/by-label
$ poweroff
END

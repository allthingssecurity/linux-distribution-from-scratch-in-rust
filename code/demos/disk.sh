# disk: mkdisk writes the root folder into an ext2 file system on a disk
# image. The machine boots with / on that disk, writes a file, and powers
# off; then it boots again, and the file is still there.
make_root
start_list "respawn sh"
show mkdisk build/root build/disk.img 16 --label ghar --owner home/asha:1000:1000
disk_machine <<'END'
expect / # 
$ grep /dev/root /proc/mounts
$ ls /root
$ echo written before the power off > /root/note
$ poweroff
END
say "and again, from the same disk"
disk_machine <<'END'
expect / # 
$ cat /root/note
$ poweroff
END

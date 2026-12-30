# coldplug: the disk was there from the start, before any devd ran. The
# kernel's message about it has gone; devd --coldplug asks again.
make_root
start_list "respawn sh"
make_data_disk
machine "${DATA_DISK[@]}" <<END
expect / # 
$ ls -l /dev/vda /dev/$CONSOLE
$ ls /dev/disk
$ devd --coldplug
$ ls -l /dev/vda /dev/$CONSOLE /dev/disk/by-label
$ poweroff
END

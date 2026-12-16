# Restore the decisions database from a backup

These steps put a nightly backup back on a fresh instance. Follow them
once for real, start to end, before the team is let in, and note how long
it took. They have not been run yet.

## What you need

- The age private key that matches the public key in the parameter
  `/decisions/backup-age-recipient`, kept outside AWS (for example in a
  password manager). Without it no backup can be read. The instance never
  holds it.
- Your own AWS sign-in, with read access to the backup bucket. The
  instance's role cannot read or list the bucket, on purpose.
- `age` and the AWS command line on your own computer, and the Session
  Manager plugin for the AWS command line.

## 1. Set up the new instance

Launch it as the README says, with the same `user-data.sh` settings. Wait
until `user-data.sh` has finished: `/var/log/cloud-init-output.log` shows
"The service answers" and then "Done". It starts with an empty database.
Do not add anyone to it.

If the old instance is still running, stop its service first, so that
nothing is written there after the backup you restore:

```sh
sudo systemctl stop decisions-pull.timer decisions.service
```

## 2. On your computer: pick a backup and decrypt it

```sh
aws s3 ls s3://EXAMPLE_BUCKET/decisions/ | tail -n 5
aws s3 cp s3://EXAMPLE_BUCKET/decisions/decisions-<time>.sqlite3.age .
age --decrypt --identity /path/to/decisions-backup-key.txt \
  --output decisions.sqlite3 decisions-<time>.sqlite3.age
sqlite3 decisions.sqlite3 'PRAGMA integrity_check;'   # must print: ok
```

Keep `decisions.sqlite3` in a private folder on your computer, and delete
it once the restore is done.

## 3. On the instance: a one-time key to carry the copy across

Session Manager has no file copy, and the plain copy must never sit in S3.
So the instance makes a throwaway key pair in memory, you encrypt the copy
to it, and the encrypted file travels through S3.

Open a shell on the instance:

```sh
aws ssm start-session --target <instance id>
```

Then, in that shell:

```sh
sudo -i
install -d -m 0700 /run/decisions-restore
age-keygen -o /run/decisions-restore/key.txt
```

`age-keygen` prints the public key (`age1...`). Copy it.

## 4. On your computer: encrypt the copy to that key and upload it

```sh
age --encrypt --recipient <the age1... key from step 3> \
  --output restore.sqlite3.age decisions.sqlite3
aws s3 cp restore.sqlite3.age s3://EXAMPLE_BUCKET/restore/restore.sqlite3.age
aws s3 presign s3://EXAMPLE_BUCKET/restore/restore.sqlite3.age --expires-in 600
```

The last command prints an address that lets anyone fetch that one file
for 10 minutes. The file is encrypted to a key that exists only in the
instance's memory. Use the address in the next step at once.

## 5. On the instance: fetch, decrypt and put it in place

Still as root in the Session Manager shell:

```sh
cd /run/decisions-restore
curl -fsS -o restore.sqlite3.age '<the address from step 4>'
age --decrypt --identity key.txt --output decisions.sqlite3 restore.sqlite3.age

systemctl stop decisions-pull.timer decisions.service
cd /var/lib/decisions
mv decisions.sqlite3 "decisions.sqlite3.empty-$(date -u +%Y%m%dT%H%M%SZ)"
rm -f decisions.sqlite3-wal decisions.sqlite3-shm
install -o decisions -g decisions -m 0600 /run/decisions-restore/decisions.sqlite3 decisions.sqlite3
systemctl start decisions.service decisions-pull.timer

rm -rf /run/decisions-restore
```

Stopping the pull timer as well keeps it from starting the service in the
middle. The `-wal` and `-shm` files belong to the file being replaced, so
they go too.

## 6. Check it

On the instance:

```sh
curl -fsS http://127.0.0.1:8080/api/v1/health
docker exec decisions decisions-service person list
docker exec decisions decisions-service device list
```

From outside:

```sh
curl -fsS https://decisions.example.org/api/v1/health
```

Then sign in on the web page and open a decision you know. The app on a
computer whose device was made before the backup works with its old
token. Devices made after the backup are not in it: make their tokens
again.

## 7. Clean up

- Delete the copy and the encrypted file on your computer.
- Delete `s3://EXAMPLE_BUCKET/restore/restore.sqlite3.age`.
- On the instance, delete the empty database moved aside in step 5 once
  the restored one works.
- If this is a move to a new instance, move the Elastic IP to it, check
  `https://decisions.example.org/api/v1/health` from outside, and only
  then terminate the old instance.

## Notes from the rehearsal

Write here, after the first real run: the date, how long it took, and what
in these steps was wrong.

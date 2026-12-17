// SPDX-License-Identifier: GPL-2.0
/*
 * EmberKen kqueue for the macOS personality.
 *
 * Implements the core Darwin kqueue/kevent/kevent64 calls on top of
 * Linux poll wait queues and hrtimers:
 *   - EVFILT_READ / EVFILT_WRITE on file descriptors
 *   - EVFILT_TIMER (millisecond default, NOTE_SECONDS/USECONDS/NSECONDS)
 *   - EVFILT_USER with NOTE_TRIGGER
 * Unsupported filters return EINVAL; unsupported features (EV_RECEIPT,
 * EVFILT_MACHPORT, etc.) are reported honestly.
 */

#include <linux/anon_inodes.h>
#include <linux/file.h>
#include <linux/fs.h>
#include <linux/hrtimer.h>
#include <linux/ktime.h>
#include <linux/list.h>
#include <linux/mutex.h>
#include <linux/poll.h>
#include <linux/ptrace.h>
#include <linux/sched.h>
#include <linux/sched/signal.h>
#include <linux/slab.h>
#include <linux/timekeeping.h>
#include <linux/time64.h>
#include <linux/time_types.h>
#include <linux/types.h>
#include <linux/uaccess.h>
#include <linux/wait.h>

#include <linux/emberken_macos.h>
#include "macos.h"

/* Linux errno values used by this file are returned to macos.c, which
 * converts them to Darwin errno numbers for the BSD syscall ABI. */
#define EMBERK_KQ_MAX_CHANGES	4096

struct emberk_knote {
	struct list_head link;
	u64 ident;
	s16 filter;
	u16 flags;
	u32 fflags;
	s64 data;
	u64 udata;
	u64 ext[2];
	bool enabled;
	bool triggered;
	struct file *fp;
	u64 interval_ns;
	u64 next_expiry_ns;
};

struct emberk_kq {
	struct mutex lock;
	struct list_head knotes;
	wait_queue_head_t wq;
};

static u64 emberk_timer_interval_ns(u32 fflags, s64 data)
{
	u64 d;

	if (data <= 0)
		return 0;
	d = (u64)data;
	if (fflags & EMBERK_NOTE_SECONDS) {
		if (d > U64_MAX / NSEC_PER_SEC)
			return 0;
		return d * NSEC_PER_SEC;
	}
	if (fflags & EMBERK_NOTE_USECONDS) {
		if (d > U64_MAX / NSEC_PER_USEC)
			return 0;
		return d * NSEC_PER_USEC;
	}
	if (fflags & EMBERK_NOTE_NSECONDS)
		return d;
	if (d > U64_MAX / NSEC_PER_MSEC)
		return 0;
	return d * NSEC_PER_MSEC;
}

static struct emberk_knote *kq_find(struct emberk_kq *kq, u64 ident, s16 filter)
{
	struct emberk_knote *kn;

	list_for_each_entry(kn, &kq->knotes, link) {
		if (kn->ident == ident && kn->filter == filter)
			return kn;
	}
	return NULL;
}

static void kq_remove_knote(struct emberk_kq *kq, struct emberk_knote *kn)
{
	list_del(&kn->link);
	if (kn->fp)
		fput(kn->fp);
	kfree(kn);
	(void)kq;
}

static int kq_apply_change(struct emberk_kq *kq, struct emberk_kevent64 *ch,
			   bool has_add, bool has_del, bool has_en, bool has_dis)
{
	struct emberk_knote *kn;
	u64 now;
	bool fresh = false;

	if (ch->flags & (EMBERK_EV_RECEIPT))
		return -EINVAL;

	if (has_del) {
		kn = kq_find(kq, ch->ident, ch->filter);
		if (!kn)
			return -ENOENT;
		kq_remove_knote(kq, kn);
		return 0;
	}

	kn = kq_find(kq, ch->ident, ch->filter);
	if (has_add) {
		if (!kn) {
			kn = kzalloc(sizeof(*kn), GFP_KERNEL);
			if (!kn)
				return -ENOMEM;
			kn->ident = ch->ident;
			kn->filter = ch->filter;
			kn->enabled = true;
			list_add_tail(&kn->link, &kq->knotes);
			fresh = true;
		}
		kn->flags = ch->flags & ~(EMBERK_EV_ADD | EMBERK_EV_ENABLE |
					  EMBERK_EV_DISABLE);
		kn->fflags = ch->fflags;
		kn->data = ch->data;
		kn->udata = ch->udata;
		kn->ext[0] = ch->ext[0];
		kn->ext[1] = ch->ext[1];

		switch (kn->filter) {
		case EMBERK_EVFILT_READ:
		case EMBERK_EVFILT_WRITE:
			if (!kn->fp) {
				if (kn->ident > 0x7fffffffULL) {
					if (fresh)
						kq_remove_knote(kq, kn);
					return -EBADF;
				}
				kn->fp = fget((unsigned int)kn->ident);
				if (!kn->fp) {
					if (fresh)
						kq_remove_knote(kq, kn);
					return -EBADF;
				}
			}
			break;
		case EMBERK_EVFILT_TIMER:
			if (kn->fflags & EMBERK_NOTE_ABSOLUTE) {
				if (fresh)
					kq_remove_knote(kq, kn);
				return -EINVAL;
			}
			kn->interval_ns =
				emberk_timer_interval_ns(kn->fflags, kn->data);
			if (!kn->interval_ns) {
				if (fresh)
					kq_remove_knote(kq, kn);
				return -EINVAL;
			}
			now = ktime_get_ns();
			kn->next_expiry_ns = now + kn->interval_ns;
			break;
		case EMBERK_EVFILT_USER:
			kn->fflags &= EMBERK_NOTE_FFLAGSMASK;
			kn->triggered = !!(ch->fflags & EMBERK_NOTE_TRIGGER);
			break;
		default:
			if (fresh)
				kq_remove_knote(kq, kn);
			return -EINVAL;
		}
		if (has_dis || (ch->flags & EMBERK_EV_DISABLE))
			kn->enabled = false;
		else
			kn->enabled = true;
		return 0;
	}

	if (!kn) {
		if (ch->filter == EMBERK_EVFILT_USER &&
		    (ch->fflags & EMBERK_NOTE_TRIGGER))
			return -ENOENT;
		return -ENOENT;
	}
	if (has_en)
		kn->enabled = true;
	if (has_dis)
		kn->enabled = false;
	kn->udata = ch->udata;
	if (kn->filter == EMBERK_EVFILT_USER) {
		u32 ctrl = ch->fflags & EMBERK_NOTE_FFCTRLMASK;
		u32 low = ch->fflags & EMBERK_NOTE_FFLAGSMASK;

		if (ctrl == EMBERK_NOTE_FFAND)
			kn->fflags &= low;
		else if (ctrl == EMBERK_NOTE_FFOR)
			kn->fflags |= low;
		else if (ctrl == EMBERK_NOTE_FFCOPY ||
			 ctrl == EMBERK_NOTE_FFNOP)
			kn->fflags = low;
		if (ch->fflags & EMBERK_NOTE_TRIGGER) {
			kn->triggered = true;
			wake_up_interruptible_all(&kq->wq);
		}
	}
	return 0;
}

static bool kq_knote_ready(struct emberk_knote *kn, u64 now,
			   struct emberk_kevent64 *out)
{
	memset(out, 0, sizeof(*out));
	out->ident = kn->ident;
	out->filter = kn->filter;
	out->udata = kn->udata;
	out->flags = kn->flags & (EMBERK_EV_ONESHOT | EMBERK_EV_CLEAR |
				  EMBERK_EV_DISPATCH);

	switch (kn->filter) {
	case EMBERK_EVFILT_READ:
	case EMBERK_EVFILT_WRITE: {
		__poll_t mask;

		if (!kn->fp || !kn->enabled)
			return false;
		mask = vfs_poll(kn->fp, NULL);
		if (kn->filter == EMBERK_EVFILT_READ) {
			if (!(mask & (EPOLLIN | EPOLLRDNORM | EPOLLHUP |
				      EPOLLERR)))
				return false;
		} else {
			if (!(mask & (EPOLLOUT | EPOLLWRNORM | EPOLLHUP |
				      EPOLLERR)))
				return false;
		}
		if (mask & (EPOLLHUP | EPOLLERR))
			out->flags |= EMBERK_EV_EOF;
		out->fflags = 0;
		out->data = 1;
		return true;
	}
	case EMBERK_EVFILT_TIMER:
		if (!kn->enabled || now < kn->next_expiry_ns)
			return false;
		out->fflags = 0;
		out->data = 0;
		return true;
	case EMBERK_EVFILT_USER:
		if (!kn->enabled || !kn->triggered)
			return false;
		out->fflags = kn->fflags;
		out->data = 0;
		return true;
	default:
		return false;
	}
}

static int kq_collect(struct emberk_kq *kq, struct emberk_kevent64 *out,
		      int maxevents)
{
	struct emberk_knote *kn, *tmp;
	u64 now = ktime_get_ns();
	int n = 0;

	list_for_each_entry_safe(kn, tmp, &kq->knotes, link) {
		if (n >= maxevents)
			break;
		if (!kq_knote_ready(kn, now, &out[n]))
			continue;
		n++;
		if (kn->filter == EMBERK_EVFILT_TIMER) {
			if (kn->flags & EMBERK_EV_ONESHOT) {
				kq_remove_knote(kq, kn);
				continue;
			}
			kn->next_expiry_ns = now + kn->interval_ns;
		}
		if (kn->filter == EMBERK_EVFILT_USER) {
			if ((kn->flags & (EMBERK_EV_CLEAR | EMBERK_EV_ONESHOT |
					  EMBERK_EV_DISPATCH)))
				kn->triggered = false;
		}
		if (kn->flags & EMBERK_EV_ONESHOT) {
			kq_remove_knote(kq, kn);
		} else if (kn->flags & EMBERK_EV_DISPATCH) {
			kn->enabled = false;
		}
	}
	return n;
}

static u64 kq_next_timer_ns(struct emberk_kq *kq)
{
	struct emberk_knote *kn;
	u64 next = U64_MAX;

	list_for_each_entry(kn, &kq->knotes, link) {
		if (kn->filter != EMBERK_EVFILT_TIMER || !kn->enabled)
			continue;
		if (kn->next_expiry_ns < next)
			next = kn->next_expiry_ns;
	}
	return next;
}

static __poll_t emberk_kq_poll(struct file *file, poll_table *pt)
{
	struct emberk_kq *kq = file->private_data;
	struct emberk_knote *kn;
	__poll_t mask = 0;
	u64 now = ktime_get_ns();

	if (pt)
		poll_wait(file, &kq->wq, pt);
	mutex_lock(&kq->lock);
	list_for_each_entry(kn, &kq->knotes, link) {
		if (!kn->enabled)
			continue;
		if (kn->filter == EMBERK_EVFILT_READ ||
		    kn->filter == EMBERK_EVFILT_WRITE) {
			__poll_t fm = kn->fp ? vfs_poll(kn->fp, pt) : 0;

			if (kn->filter == EMBERK_EVFILT_READ) {
				if (fm & (EPOLLIN | EPOLLRDNORM | EPOLLHUP |
					  EPOLLERR))
					mask |= EPOLLIN | EPOLLRDNORM;
			} else {
				if (fm & (EPOLLOUT | EPOLLWRNORM | EPOLLHUP |
					  EPOLLERR))
					mask |= EPOLLOUT | EPOLLWRNORM;
			}
		} else if (kn->filter == EMBERK_EVFILT_TIMER) {
			if (now >= kn->next_expiry_ns)
				mask |= EPOLLIN | EPOLLRDNORM;
		} else if (kn->filter == EMBERK_EVFILT_USER) {
			if (kn->triggered)
				mask |= EPOLLIN | EPOLLRDNORM;
		}
	}
	mutex_unlock(&kq->lock);
	return mask;
}

static int emberk_kq_release(struct inode *inode, struct file *file)
{
	struct emberk_kq *kq = file->private_data;
	struct emberk_knote *kn, *tmp;

	mutex_lock(&kq->lock);
	list_for_each_entry_safe(kn, tmp, &kq->knotes, link)
		kq_remove_knote(kq, kn);
	mutex_unlock(&kq->lock);
	mutex_destroy(&kq->lock);
	kfree(kq);
	return 0;
}

static const struct file_operations emberk_kq_fops = {
	.release = emberk_kq_release,
	.poll = emberk_kq_poll,
};

long emberk_bsd_kqueue(struct pt_regs *regs)
{
	struct emberk_kq *kq;
	int fd;

	(void)regs;
	kq = kzalloc(sizeof(*kq), GFP_KERNEL);
	if (!kq)
		return -ENOMEM;
	mutex_init(&kq->lock);
	INIT_LIST_HEAD(&kq->knotes);
	init_waitqueue_head(&kq->wq);
	fd = anon_inode_getfd("kqueue", &emberk_kq_fops, kq, O_RDWR | O_CLOEXEC);
	if (fd < 0) {
		mutex_destroy(&kq->lock);
		kfree(kq);
		return fd;
	}
	return fd;
}

long emberk_bsd_kevent(struct pt_regs *regs, bool is64)
{
	int fd = (int)regs->di;
	void __user *changelist = (void __user *)regs->si;
	int nchanges = (int)regs->dx;
	void __user *eventlist = (void __user *)regs->r10;
	int nevents = (int)regs->r8;
	u32 flags64 = is64 ? (u32)regs->r9 : 0;
	void __user *timeoutp = is64 ? NULL :
		(void __user *)regs->r9;
	struct file *kqfile;
	struct emberk_kq *kq;
	struct emberk_kevent64 *changes = NULL;
	struct emberk_kevent64 *events = NULL;
	u64 err_ident = 0;
	s16 err_filter = 0;
	int i, nout = 0, err = 0;
	u64 deadline_ns = U64_MAX;
	bool nonblock = false;
	struct poll_wqueues table;
	bool registered = false;

	(void)flags64;
	if (nchanges < 0 || nevents < 0)
		return -EINVAL;
	if (nchanges > EMBERK_KQ_MAX_CHANGES || nevents > EMBERK_KQ_MAX_CHANGES)
		return -EINVAL;

	kqfile = fget(fd);
	if (!kqfile)
		return -EBADF;
	if (kqfile->f_op != &emberk_kq_fops) {
		fput(kqfile);
		return -EBADF;
	}
	kq = kqfile->private_data;

	if (nevents > 0) {
		events = kcalloc(nevents, sizeof(*events), GFP_KERNEL);
		if (!events) {
			fput(kqfile);
			return -ENOMEM;
		}
	}

	if (nchanges > 0) {
		changes = kcalloc(nchanges, sizeof(*changes), GFP_KERNEL);
		if (!changes) {
			fput(kqfile);
			return -ENOMEM;
		}
		for (i = 0; i < nchanges; i++) {
			if (is64) {
				struct emberk_kevent64 ch64;

				if (copy_from_user(&ch64,
				    (char __user *)changelist +
				    i * sizeof(struct emberk_kevent64),
				    sizeof(ch64))) {
					err = -EFAULT;
					break;
				}
				changes[i] = ch64;
			} else {
				struct emberk_kevent ch32;

				if (copy_from_user(&ch32,
				    (char __user *)changelist +
				    i * sizeof(struct emberk_kevent),
				    sizeof(ch32))) {
					err = -EFAULT;
					break;
				}
				memset(&changes[i], 0, sizeof(changes[i]));
				changes[i].ident = ch32.ident;
				changes[i].filter = ch32.filter;
				changes[i].flags = ch32.flags;
				changes[i].fflags = ch32.fflags;
				changes[i].data = ch32.data;
				changes[i].udata = ch32.udata;
			}
			{
				bool add = !!(changes[i].flags & EMBERK_EV_ADD);
				bool del = !!(changes[i].flags & EMBERK_EV_DELETE);
				bool en = !!(changes[i].flags & EMBERK_EV_ENABLE);
				bool dis = !!(changes[i].flags & EMBERK_EV_DISABLE);

				if (!add && !del && !en && !dis) {
					/* EVFILT_USER trigger-only change. */
					if (changes[i].filter != EMBERK_EVFILT_USER) {
						err = -EINVAL;
						break;
					}
				}
				mutex_lock(&kq->lock);
				err = kq_apply_change(kq, &changes[i], add, del,
						      en, dis);
				mutex_unlock(&kq->lock);
				if (err) {
					err_ident = changes[i].ident;
					err_filter = changes[i].filter;
					break;
				}
			}
		}
	}

		if (changes) {
		kfree(changes);
		changes = NULL;
	}

	if (err) {
		if (nevents > 0 && events && err != -EFAULT) {
			memset(&events[0], 0, sizeof(events[0]));
			events[0].ident = err_ident;
			events[0].filter = err_filter;
			events[0].flags = EMBERK_EV_ERROR;
			events[0].data = emberk_errno_to_darwin(-err);
			nout = 1;
			err = 0;
		} else {
			if (events)
				kfree(events);
			fput(kqfile);
			return err;
		}
	}

	if (nevents > 0 && nout == 0) {
		struct __kernel_timespec ts;

		if (timeoutp) {
			if (copy_from_user(&ts, timeoutp, sizeof(ts))) {
				kfree(events);
				fput(kqfile);
				return -EFAULT;
			}
			if (ts.tv_sec < 0 || ts.tv_nsec < 0 ||
			    ts.tv_nsec >= NSEC_PER_SEC) {
				kfree(events);
				fput(kqfile);
				return -EINVAL;
			}
			if (!ts.tv_sec && !ts.tv_nsec) {
				nonblock = true;
			} else {
				u64 add = (u64)ts.tv_sec * NSEC_PER_SEC +
					  (u64)ts.tv_nsec;

				deadline_ns = ktime_get_ns() + add;
			}
		}

		poll_initwait(&table);
		for (;;) {
			u64 next_timer, wake_ns;

			mutex_lock(&kq->lock);
			nout = kq_collect(kq, events, nevents);
			next_timer = kq_next_timer_ns(kq);
			mutex_unlock(&kq->lock);
			if (nout > 0)
				break;
			if (nonblock ||
			    (deadline_ns != U64_MAX &&
			     ktime_get_ns() >= deadline_ns)) {
				nout = 0;
				break;
			}
			if (signal_pending(current)) {
				err = -EINTR;
				break;
			}
			if (!registered) {
				table.triggered = 0;
				vfs_poll(kqfile, &table.pt);
				table.pt._qproc = NULL;
				registered = true;
				mutex_lock(&kq->lock);
				nout = kq_collect(kq, events, nevents);
				next_timer = kq_next_timer_ns(kq);
				mutex_unlock(&kq->lock);
				if (nout > 0)
					break;
			}
			wake_ns = deadline_ns;
			if (next_timer < wake_ns)
				wake_ns = next_timer;
			set_current_state(TASK_INTERRUPTIBLE);
			if (wake_ns == U64_MAX) {
				schedule_timeout(MAX_SCHEDULE_TIMEOUT);
			} else {
				ktime_t exp = ns_to_ktime(wake_ns);

				if (!table.triggered)
					schedule_hrtimeout(&exp,
							   HRTIMER_MODE_ABS);
			}
			__set_current_state(TASK_RUNNING);
			smp_store_mb(table.triggered, 0);
		}
		poll_freewait(&table);
	}

	if (err) {
		if (events)
			kfree(events);
		fput(kqfile);
		return err;
	}

	if (nout > 0) {
		for (i = 0; i < nout; i++) {
			if (is64) {
				if (copy_to_user((char __user *)eventlist +
				    i * sizeof(struct emberk_kevent64),
				    &events[i],
				    sizeof(struct emberk_kevent64))) {
					fput(kqfile);
					if (events) kfree(events);
					return -EFAULT;
				}
			} else {
				struct emberk_kevent ev32;

				ev32.ident = events[i].ident;
				ev32.filter = events[i].filter;
				ev32.flags = events[i].flags;
				ev32.fflags = events[i].fflags;
				ev32.data = events[i].data;
				ev32.udata = events[i].udata;
				if (copy_to_user((char __user *)eventlist +
				    i * sizeof(struct emberk_kevent),
				    &ev32, sizeof(struct emberk_kevent))) {
					fput(kqfile);
					if (events) kfree(events);
					return -EFAULT;
				}
			}
		}
	}
	if (events)
		kfree(events);
	fput(kqfile);
	return nout;
}

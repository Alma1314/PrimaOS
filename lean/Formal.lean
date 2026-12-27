import Formal.State
import Formal.Bootstrap
import Formal.ExcResume
import Formal.Derive
import Formal.Forest
import Formal.KernelHandle
import Formal.KernelHandleTable
import Formal.Location
import Formal.Move
import Formal.Container
import Formal.Subscription
import Formal.Audit
import Formal.AuditQuery
import Formal.Tlb
import Formal.Memseg
import Formal.Cow
import Formal.Revoke
import Formal.Drop
import Formal.Quota
import Formal.QuotaPool
import Formal.CpuQuota
import Formal.Incarnation
import Formal.AuthoritySlot
import Formal.AuditArchive
import Formal.RecoveryDedup
import Formal.RecoveryUnknown
import Formal.RecoveryWAL
import Formal.Supervisor
import Formal.SpaceQuota
import Formal.DmaQuiesce

-- BLK-001 入口：声明模型目标清单；import 各模型模块使 lake build 覆盖 Formal.*。

def smokeState : Formal.State := { caps := fun _ => none, booted := false }

#eval smokeState        -- { caps := <function>, booted := false }
#eval Formal.bootedState.booted  -- true
